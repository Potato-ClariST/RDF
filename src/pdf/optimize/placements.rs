//! Restrict rewriting to a single, unambiguous use of an image. References to
//! masks, thumbnails, annotations and other resource dictionaries count too.
use super::*;
use lopdf::{Dictionary, content::Content};
use std::collections::{HashMap, HashSet};

const MAX_CONTENT: usize = 8 * 1024 * 1024;
type References = HashMap<ObjectId, usize>;

#[derive(Clone, Copy, Debug)]
pub(super) struct Placement {
    pub id: ObjectId,
    pub page: i32,
    pub inches: [f32; 2],
}

#[derive(Default)]
struct Inventory {
    refs: References,
    images: HashSet<ObjectId>,
    masks: HashSet<ObjectId>,
    shared: HashSet<ObjectId>,
    placed: HashMap<ObjectId, Placement>,
}

fn name<'a>(dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    dict.get(key).ok()?.as_name().ok()
}

impl Inventory {
    fn scan(&mut self, object: &Object, depth: u32) -> Result<()> {
        ensure!(depth < 96, "圖片資源過於複雜，無法確認是否共用");
        match object {
            Object::Reference(id) => *self.refs.entry(*id).or_default() += 1,
            Object::Array(items) => {
                for item in items {
                    self.scan(item, depth + 1)?;
                }
            }
            Object::Dictionary(dict) | Object::Stream(lopdf::Stream { dict, .. }) => {
                ensure!(
                    !matches!(name(dict, b"Type"), Some(b"Sig" | b"DocTimeStamp"))
                        && !(dict.has(b"ByteRange") && dict.has(b"Contents")),
                    "偵測到簽章資料，無法最佳化"
                );
                for (key, child) in dict.iter() {
                    if matches!(key.as_slice(), b"Mask" | b"SMask")
                        && let Ok(id) = child.as_reference()
                    {
                        self.masks.insert(id);
                    }
                    self.scan(child, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn resources<'a>(&self, pdf: &'a File, object: &'a Object) -> Option<(&'a Dictionary, bool)> {
        match object {
            Object::Dictionary(dict) => Some((dict, false)),
            Object::Reference(id) => Some((
                pdf.objects.get(id)?.as_dict().ok()?,
                self.refs.get(id) != Some(&1),
            )),
            _ => None,
        }
    }

    fn inspect_page(&mut self, pdf: &File, id: ObjectId, index: i32) {
        let Some(page) = pdf.objects.get(&id).and_then(|o| o.as_dict().ok()) else {
            return;
        };
        // Inherited and nested resources are intentionally left alone.
        let Some((resources, common)) = page
            .get(b"Resources")
            .ok()
            .and_then(|r| self.resources(pdf, r))
        else {
            return;
        };
        let Some((objects, multiple)) = resources
            .get(b"XObject")
            .ok()
            .and_then(|r| self.resources(pdf, r))
        else {
            return;
        };
        if common || multiple {
            self.shared
                .extend(objects.iter().filter_map(|(_, v)| v.as_reference().ok()));
            return;
        }
        if let Ok(colors) = resources.get(b"ColorSpace") {
            let Some((colors, _)) = self.resources(pdf, colors) else {
                return;
            };
            if colors.has(b"DefaultRGB") || colors.has(b"DefaultGray") {
                return;
            }
        }
        // A resource-less form can use the page's image by name, without an
        // extra object reference. Such usage cannot be safely counted here.
        if objects.iter().any(|(_, value)| {
            let Some(stream) = value
                .as_reference()
                .ok()
                .and_then(|id| pdf.objects.get(&id))
                .and_then(|o| o.as_stream().ok())
            else {
                return true;
            };
            name(&stream.dict, b"Subtype") != Some(b"Image") && !stream.dict.has(b"Resources")
        }) {
            return;
        }
        let unit = match page.get(b"UserUnit") {
            Ok(u) => match u.as_float() {
                Ok(value) if value.is_finite() && value > 0. => value,
                _ => return,
            },
            Err(_) => 1.,
        };
        let Some(found) = placements(pdf, id, objects, index, unit) else {
            return;
        };
        for item in found {
            if self.placed.insert(item.id, item).is_some() {
                self.shared.insert(item.id);
            }
        }
    }
}

pub(super) fn collect(pdf: &File, job: &Job, skipped: &mut Skipped) -> Result<Vec<Placement>> {
    let mut inventory = Inventory::default();
    for (&id, object) in &pdf.objects {
        job.check()?;
        inventory.scan(object, 0)?;
        if let Object::Stream(stream) = object
            && name(&stream.dict, b"Subtype") == Some(b"Image")
        {
            inventory.images.insert(id);
            if [b"Mask".as_slice(), b"SMask", b"SMaskInData"]
                .iter()
                .any(|key| stream.dict.has(key))
                || stream
                    .dict
                    .get(b"ImageMask")
                    .is_ok_and(|value| !matches!(value, Object::Boolean(false)))
            {
                inventory.masks.insert(id);
            }
        }
    }
    for (n, &page) in pdf.get_pages().values().enumerate() {
        job.start_page(n as i32)?;
        inventory.inspect_page(pdf, page, n as i32);
    }
    let mut out = Vec::new();
    for id in inventory.images {
        if inventory.masks.contains(&id) {
            skipped.masks += 1;
        } else if inventory.shared.contains(&id) || inventory.refs.get(&id).is_some_and(|&v| v > 1)
        {
            skipped.shared += 1;
        } else if let Some(placement) = inventory.placed.remove(&id) {
            out.push(placement);
        } else {
            skipped.unsupported += 1;
        }
    }
    out.sort_by_key(|p| (p.page, p.id));
    Ok(out)
}

fn placements(
    pdf: &File,
    page: ObjectId,
    objects: &Dictionary,
    index: i32,
    unit: f32,
) -> Option<Vec<Placement>> {
    let mut bytes = Vec::new();
    for id in pdf.get_page_contents(page) {
        let stream = pdf.get_object(id).ok()?.as_stream().ok()?;
        let max = MAX_CONTENT.checked_sub(bytes.len() + 1)?;
        bytes.extend_from_slice(&stream.decompressed_content_with_limit(max).ok()?);
        bytes.push(b'\n');
    }
    // A permissive prefix parse could miss a second use of the same image.
    let content = Content::decode_strict(&bytes).ok()?;
    let mut out = Vec::new();
    let mut matrix = [unit, 0., 0., unit];
    let mut stack = Vec::new();
    for op in content.operations {
        match op.operator.as_str() {
            "q" => stack.push(matrix),
            "Q" => matrix = stack.pop()?,
            "cm" => {
                let [a, b, c, d, _, _]: [f32; 6] = op
                    .operands
                    .iter()
                    .map(Object::as_float)
                    .collect::<lopdf::Result<Vec<_>>>()
                    .ok()?
                    .try_into()
                    .ok()?;
                let [x, y, u, v] = matrix;
                matrix = [x * a + u * b, y * a + v * b, x * c + u * d, y * c + v * d];
                if !matrix.iter().all(|c| c.is_finite()) {
                    return None;
                }
            }
            "Do" => {
                if op.operands.len() != 1 {
                    return None;
                }
                let name = op.operands.first()?.as_name().ok()?;
                let id = objects.get(name).ok()?.as_reference().ok()?;
                let [a, b, c, d] = matrix;
                let (w, h) = (a.hypot(b), c.hypot(d));
                if !(w > 0. && h > 0.) || (a * c + b * d).abs() > w * h * 0.001 {
                    return None;
                }
                out.push(Placement {
                    id,
                    page: index,
                    inches: [w / 72., h / 72.],
                });
            }
            "BI" | "ID" | "EI" => return None,
            "BDC" | "BMC" if op.operands.first().and_then(|o| o.as_name().ok()) == Some(b"OC") => {
                return None;
            }
            _ => {}
        }
    }
    stack.is_empty().then_some(out)
}

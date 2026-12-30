//! Emit only statically defined operators and newly constructed resources.
use super::*;
use crate::placed_text::{Font, add_stream};
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

pub(super) struct Clean {
    pdf: Document,
    tree: ObjectId,
    kids: Vec<Object>,
    bytes: usize,
}

pub(super) fn color(rgb: [u8; 3]) -> String {
    let [r, g, b] = rgb.map(|v| f32::from(v) / 255.);
    format!("{r:.7} {g:.7} {b:.7}")
}

fn operators(pdf: &mut Document, items: &[Item], resources: &mut Dictionary) -> Result<String> {
    let mut fonts = Dictionary::new();
    let mut lookup = HashMap::new();
    let mut local: [BTreeSet<char>; 2] = Default::default();
    for item in items {
        let Paint::Text(run) = &item.paint else {
            continue;
        };
        if let Face::Local(bold) = run.face {
            local[usize::from(bold)].extend(run.value.chars());
        } else if let Face::Standard(face) = run.face
            && !lookup.contains_key(&run.face)
        {
            let id = pdf.add_object(dictionary! {
                "Type"=>"Font","Subtype"=>"Type1","Encoding"=>"WinAnsiEncoding","BaseFont"=>face,
            });
            let name = format!("F{}", lookup.len());
            fonts.set(name.as_bytes(), id);
            lookup.insert(run.face, (name, None));
        }
    }
    for (i, letters) in local.into_iter().enumerate() {
        if letters.is_empty() {
            continue;
        }
        let text = letters.into_iter().collect::<String>();
        let (font, id) = Font::build(pdf, &text, i != 0)?;
        let name = format!("F{}", lookup.len());
        fonts.set(name.as_bytes(), id);
        lookup.insert(Face::Local(i != 0), (name, Some(font)));
    }
    if !fonts.is_empty() {
        resources.set("Font", fonts);
    }
    let mut output = String::new();
    for item in items {
        match &item.paint {
            Paint::Drawing(commands) => writeln!(output, "q {commands} Q")?,
            Paint::Text(run) => {
                let (name, font) = lookup.get(&run.face).context(INVALID)?;
                write!(output, "q {} rg ", color(run.color))?;
                if let Some(font) = font {
                    let line = font.line(&run.value, run.size, run.matrix)?;
                    writeln!(
                        output,
                        "{} Q",
                        line.replacen("/F0 ", &format!("/{name} "), 1)
                    )?;
                } else {
                    let m = run.matrix;
                    write!(
                        output,
                        "BT {:.7} {:.7} {:.7} {:.7} {:.7} {:.7} Tm /{name} {:.6} Tf 0 Tr <",
                        m.a(),
                        m.b(),
                        m.c(),
                        m.d(),
                        m.e(),
                        m.f(),
                        run.size
                    )?;
                    ensure!(run.value.is_ascii(), INVALID);
                    for byte in run.value.as_bytes() {
                        write!(output, "{byte:02X}")?;
                    }
                    output.push_str("> Tj ET Q\n");
                }
            }
        }
    }
    Ok(output)
}

impl Clean {
    pub(super) fn new() -> Self {
        let mut pdf = Document::with_version("1.7");
        pdf.reference_table.cross_reference_type = lopdf::xref::XrefType::CrossReferenceTable;
        let tree = pdf.new_object_id();
        Self {
            pdf,
            tree,
            kids: Vec::new(),
            bytes: 0,
        }
    }

    pub(super) fn page(
        &mut self,
        size: Vec2,
        photo: Option<RgbImage>,
        items: &[Item],
    ) -> Result<()> {
        let start = self.pdf.max_id + 1;
        let mut resources = Dictionary::new();
        let mut commands = String::new();
        if let Some(photo) = photo {
            let id = self.pdf.add_object(raster(photo)?);
            resources.set("XObject", dictionary! {"Background"=>id});
            writeln!(
                commands,
                "q {:.7} 0 0 {:.7} 0 0 cm /Background Do Q",
                size.x, size.y
            )?;
        }
        commands.push_str(&operators(&mut self.pdf, items, &mut resources)?);
        let content = add_stream(&mut self.pdf, Dictionary::new(), commands.into_bytes())?;
        let id = self.pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>self.tree,
            "MediaBox"=>vec![0.into(),0.into(),size.x.into(),size.y.into()],
            "Resources"=>resources,"Contents"=>content,
        });
        self.kids.push(Object::Reference(id));
        for (_, object) in self.pdf.objects.range((start, 0)..) {
            if let Object::Stream(stream) = object {
                self.bytes = self.bytes.saturating_add(stream.content.len());
            }
        }
        ensure!(self.bytes <= LIMIT, TOO_BIG);
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<Vec<u8>> {
        self.pdf.objects.insert(
            self.tree,
            dictionary! {
                "Type"=>"Pages","Count"=>self.kids.len() as i64,"Kids"=>self.kids,
            }
            .into(),
        );
        let root = self
            .pdf
            .add_object(dictionary! {"Type"=>"Catalog","Pages"=>self.tree});
        self.pdf.trailer.set("Root", root);
        ensure!(self.pdf.prune_objects().is_empty(), INVALID);
        let mut data = Vec::new();
        self.pdf.save_to(&mut data)?;
        ensure!(data.len() <= LIMIT, TOO_BIG);
        Ok(data)
    }
}

pub(super) fn trial(size: Vec2, items: &[Item]) -> Result<Vec<u8>> {
    let mut clean = Clean::new();
    clean.page(size, None, items)?;
    clean.finish()
}

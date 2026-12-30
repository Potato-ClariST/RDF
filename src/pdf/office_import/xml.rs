//! Bounded OOXML part parser. No DTD, external entity or stylesheet processing.
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
const LIMIT: &str = "Office XML 過大或結構過深";
const INVALID: &str = "Office XML 結構不支援或已損壞";

#[derive(Debug, Default)]
pub(super) struct Node {
    pub name: String,
    attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
            .or_else(|| {
                let local = name.strip_prefix("r:").unwrap_or(name);
                self.attrs.iter().find_map(|(key, value)| {
                    key.rsplit_once(':')
                        .and_then(|(_, attr)| (attr == local).then_some(value.as_str()))
                })
            })
    }

    pub fn num(&self, name: &str) -> Option<f32> {
        self.attr(name)?
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
    }

    pub fn int(&self, name: &str) -> Option<usize> {
        self.attr(name)?.parse().ok()
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|n| n.name == name)
    }

    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |n| n.name == name)
    }

    pub fn find(&self, name: &str) -> Option<&Node> {
        if self.name == name {
            Some(self)
        } else {
            self.children.iter().find_map(|n| n.find(name))
        }
    }

    pub fn collect_text(&self, tag: &str, output: &mut String) {
        if self.name == tag {
            output.push_str(&self.text);
        }
        for child in &self.children {
            child.collect_text(tag, output);
        }
    }

    fn start(event: &BytesStart<'_>) -> Result<Self> {
        let mut node = Self {
            name: std::str::from_utf8(event.local_name().as_ref())?.to_owned(),
            ..Default::default()
        };
        ensure!(node.name.len() <= 128, LIMIT);
        for attr in event.attributes() {
            let attr = attr?;
            if attr.key.as_ref().starts_with(b"xmlns") {
                continue;
            }
            ensure!(node.attrs.len() < 64 && attr.value.len() <= 16384, LIMIT);
            let key = std::str::from_utf8(attr.key.as_ref())?.to_owned();
            let value = attr.decoded_and_normalized_value(
                quick_xml::XmlVersion::Implicit1_0,
                event.decoder(),
            )?;
            node.attrs.push((key, value.into_owned()));
        }
        Ok(node)
    }
}

pub(super) fn parse(bytes: &[u8], job: &Job) -> Result<Node> {
    ensure!(bytes.len() <= 12 * 1024 * 1024, LIMIT);
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![Node::default()];
    let mut count = 0;
    loop {
        job.check()?;
        match reader.read_event().context(INVALID)? {
            Event::Start(event) => {
                count += 1;
                ensure!(count <= 160_000 && stack.len() <= 64, LIMIT);
                stack.push(Node::start(&event)?);
            }
            Event::End(_) => {
                let value = stack.pop().context(INVALID)?;
                stack.last_mut().context(INVALID)?.children.push(value);
            }
            Event::Text(text) => stack
                .last_mut()
                .context(INVALID)?
                .text
                .push_str(&text.xml10_content()?),
            Event::CData(text) => stack
                .last_mut()
                .context(INVALID)?
                .text
                .push_str(&text.xml10_content()?),
            Event::GeneralRef(entity) => {
                let content = stack.last_mut().context(INVALID)?;
                if let Some(ch) = entity.resolve_char_ref()? {
                    content.text.push(ch);
                } else {
                    content.text.push_str(
                        quick_xml::escape::resolve_xml_entity(&entity.decode()?)
                            .context(INVALID)?,
                    );
                }
            }
            Event::Eof => break,
            Event::Comment(_) | Event::Decl(_) => {}
            _ => anyhow::bail!("不支援包含 DTD、處理指令或特殊實體的 Office 文件"),
        }
    }
    ensure!(
        stack.len() == 1 && stack[0].children.len() == 1 && stack[0].text.trim().is_empty(),
        INVALID
    );
    Ok(stack[0].children.pop().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accepts_bounded_plain_xml() {
        let job = Job::default();
        let node = parse(
            br#"<p><r v="a&amp;b">A&amp;B&#x20;&#25991;</r><b/></p>"#,
            &job,
        )
        .unwrap();
        assert_eq!(node.child("r").unwrap().attr("v"), Some("a&b"));
        assert_eq!(node.child("r").unwrap().text, "A&B 文");
        assert!(parse(b"<p><r></p>", &job).is_err());
        assert!(parse(b"<!DOCTYPE doc><doc/>", &job).is_err());
        assert!(parse("<p>".repeat(70).as_bytes(), &job).is_err());
        assert!(parse(b"<p>&other;</p>", &job).is_err());
        job.cancel();
        assert!(parse(b"<p/>", &job).is_err());
    }
}

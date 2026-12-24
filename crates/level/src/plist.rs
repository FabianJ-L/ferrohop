use quick_xml::Reader;
use quick_xml::events::Event;

use crate::{Error, LevelEntry};

#[derive(Default)]
struct Dict {
    key: String,
    entry: LevelEntry,
    has_data: bool,
}

/// Collects every dictionary that holds level data, at any depth.
///
/// Only what describes the level itself is kept. Save files also hold account
/// details, which are never stored or returned.
pub(crate) fn levels(xml: &str) -> Result<Vec<LevelEntry>, Error> {
    let mut reader = Reader::from_str(xml);
    let mut open: Vec<Dict> = Vec::new();
    let mut found = Vec::new();
    let mut text = String::new();

    loop {
        match reader.read_event().map_err(|e| Error::Xml(e.to_string()))? {
            Event::Start(tag) => {
                text.clear();
                if is_dict(tag.name().as_ref()) {
                    open.push(Dict::default());
                }
            }
            Event::Text(t) => text.push_str(&t),
            Event::GeneralRef(r) => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    text.push(c);
                } else {
                    match quick_xml::escape::resolve_predefined_entity(&r) {
                        Some(s) => text.push_str(s),
                        None => return Err(Error::Xml(format!("unknown entity &{};", &*r))),
                    }
                }
            }
            Event::End(tag) => {
                let value = std::mem::take(&mut text);
                match tag.name().as_ref() {
                    t if is_dict(t) => {
                        if let Some(Dict { entry, has_data: true, .. }) = open.pop() {
                            found.push(entry);
                        }
                    }
                    "k" | "key" => {
                        if let Some(dict) = open.last_mut() {
                            dict.key = value;
                        }
                    }
                    "s" | "string" | "i" | "integer" => {
                        if let Some(dict) = open.last_mut() {
                            match dict.key.as_str() {
                                "k2" => dict.entry.name = value,
                                "k5" => dict.entry.creator = value,
                                "k8" => dict.entry.song = value.parse().unwrap_or(0),
                                "k45" => dict.entry.custom_song = value.parse().unwrap_or(0),
                                "k4" => {
                                    dict.entry.data = value;
                                    dict.has_data = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof if open.is_empty() => return Ok(found),
            Event::Eof => return Err(Error::Xml("file ends too early".into())),
            _ => {}
        }
    }
}

fn is_dict(tag: &str) -> bool {
    matches!(tag, "d" | "dict")
}

use libflatpak::{gio, prelude::*};
use quick_xml::{Reader, events::Event};
use std::path::Path;
#[derive(Default)]
pub struct Entry {
    pub reference: String,
    pub name: String,
    pub summary: String,
}
pub fn read(path: &Path, cancel: &gio::Cancellable) -> super::Result<Vec<Entry>> {
    let input = gio::File::for_path(path).read(Some(cancel))?;
    let decoder = gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip);
    let input = gio::ConverterInputStream::new(&input, &decoder);
    let mut bytes = Vec::new();
    loop {
        let part = input.read_bytes(65536, Some(cancel))?;
        if part.is_empty() {
            break;
        }
        if bytes.len() + part.len() > 64 * 1024 * 1024 {
            return Err("Catalog exceeds supported size".into());
        }
        bytes.extend_from_slice(&part);
    }
    parse(&bytes)
}
fn parse(bytes: &[u8]) -> super::Result<Vec<Entry>> {
    let mut reader = Reader::from_reader(bytes);
    let mut entries = Vec::new();
    let mut entry = None;
    let mut field = String::new();
    let mut stack = Vec::<Vec<u8>>::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                field.clear();
                if e.name().as_ref() == b"component" {
                    entry = Some(Entry::default());
                } else if entry.is_some()
                    && stack.last().is_some_and(|p| p == b"component")
                    && !e
                        .attributes()
                        .flatten()
                        .any(|a| a.key.as_ref() == b"xml:lang")
                {
                    match e.name().as_ref() {
                        b"name" => field = "name".into(),
                        b"summary" => field = "summary".into(),
                        b"bundle"
                            if e.attributes().flatten().any(|a| {
                                a.key.as_ref() == b"type" && a.value.as_ref() == b"flatpak"
                            }) =>
                        {
                            field = "bundle".into()
                        }
                        _ => {}
                    }
                }
                stack.push(e.name().as_ref().to_vec());
            }
            Event::Text(t) => {
                if let Some(e) = entry.as_mut() {
                    append(e, &field, &t.decode()?);
                }
            }
            Event::GeneralRef(r) => {
                if let Some(e) = entry.as_mut() {
                    let encoded = format!("&{};", r.decode()?);
                    append(e, &field, &quick_xml::escape::unescape(&encoded)?);
                }
            }
            Event::End(e) => {
                stack.pop();
                field.clear();
                if e.name().as_ref() == b"component"
                    && let Some(mut e) = entry.take()
                    && !e.reference.is_empty()
                {
                    e.name = e.name.trim().into();
                    e.summary = e.summary.trim().into();
                    e.reference = e.reference.trim().into();
                    entries.push(e);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(entries)
}
fn append(entry: &mut Entry, field: &str, text: &str) {
    match field {
        "name" => entry.name.push_str(text),
        "summary" => entry.summary.push_str(text),
        "bundle" => entry.reference.push_str(text),
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_flatpak_not_other_bundles_or_translations() {
        let entries=parse(br#"<components><component><id>org.example.App</id><name>Editor &amp; Notes</name><developer><name>Wrong Name</name></developer><name xml:lang="fr">Editeur</name><summary>Write notes</summary><bundle type="flatpak">app/org.example.App/aarch64/stable</bundle></component><component><bundle type="package">bad</bundle></component></components>"#).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Editor & Notes");
        assert_eq!(entries[0].summary, "Write notes");
    }
    #[test]
    fn invalid_xml_is_error() {
        assert!(parse(b"<components><component></broken>").is_err());
    }
}

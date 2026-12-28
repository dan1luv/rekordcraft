//! rekordbox's own key mapping files (`KeyMappings/*.mappings` in its data folder, and what
//! Export Key Mapping of its Preferences writes): a name, and keys for command numbers. The keys
//! of a preset nobody changed are not in its file.

use quick_xml::events::Event;

#[derive(Debug, Default, PartialEq)]
pub struct Mapping {
    pub name: String,
    /// The command's number and the key as rekordbox writes it: `ctrl + shift + cursor left`.
    pub keys: Vec<(u32, String)>,
}

/// A mapping's xml; `None` when it is not one.
pub fn parse(xml: &str) -> Option<Mapping> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = Mapping::default();
    let mut found = false;
    loop {
        match r.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => {
                let mut attrs = e.attributes().flatten();
                let mut attr = |name: &str| attrs.find(|a| a.key.0 == name).and_then(|a| unescape(&a.value));
                match e.name().0 {
                    "VALUE" if attr("name").as_deref() == Some("keyMappingName") => {
                        out.name = attr("val").unwrap_or_default();
                        found = true;
                    }
                    "KEYMAPPINGS" => found = true,
                    "MAPPING" => {
                        // In the order rekordbox writes them.
                        let id = attr("commandId").and_then(|v| u32::from_str_radix(&v, 16).ok());
                        if let (Some(id), Some(key)) = (id, attr("key")) {
                            out.keys.push((id, key));
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    found.then_some(out)
}

fn unescape(v: &str) -> Option<String> {
    quick_xml::escape::unescape(v).ok().map(|s| s.into_owned())
}

#[test]
fn a_mapping_file_is_read() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PROPERTIES>
  <VALUE name="keyMappingName" val="Club &amp; bar"/>
  <VALUE name="keyMappingXml">
    <KEYMAPPINGS basedOnDefaults="0">
      <MAPPING commandId="b12f" description="x" key="ctrl + shift + cursor left"/>
      <MAPPING commandId="3006" description="&#1054;" key="Z"/>
    </KEYMAPPINGS>
  </VALUE>
</PROPERTIES>"#;
    let m = parse(xml).unwrap();
    assert_eq!(m.name, "Club & bar");
    assert_eq!(m.keys, [(0xb12f, "ctrl + shift + cursor left".to_string()), (0x3006, "Z".to_string())]);
    assert!(parse("[Channel1]\nplay z\n").is_none());
}

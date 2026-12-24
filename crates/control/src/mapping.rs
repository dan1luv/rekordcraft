//! Mixxx controller mapping files (`*.midi.xml`, `*.hid.xml`, `*.bulk.xml`), read as Mixxx reads
//! them (`src/controllers/legacycontrollermappingfilehandler.cpp` and
//! `midi/legacymidicontrollermappingfilehandler.cpp`, GPL-2.0-or-later).

use std::path::{Path, PathBuf};

/// The script every mapping gets first.
pub const COMMON_SCRIPT: &str = "common-controller-scripts.js";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Midi,
    Hid,
    Bulk,
}

impl Protocol {
    pub fn of(path: &Path) -> Option<Protocol> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if name.ends_with(".midi.xml") {
            Some(Protocol::Midi)
        } else if name.ends_with(".hid.xml") {
            Some(Protocol::Hid)
        } else if name.ends_with(".bulk.xml") {
            Some(Protocol::Bulk)
        } else {
            None
        }
    }
}

/// Input options (`<options>`), as Mixxx's `MidiOption` flags.
pub mod opt {
    pub const INVERT: u32 = 1 << 0;
    pub const ROT64: u32 = 1 << 1;
    pub const ROT64_INV: u32 = 1 << 2;
    pub const ROT64_FAST: u32 = 1 << 3;
    pub const DIFF: u32 = 1 << 4;
    pub const BUTTON: u32 = 1 << 5;
    pub const SWITCH: u32 = 1 << 6;
    pub const HERC_JOG: u32 = 1 << 7;
    pub const SELECT_KNOB: u32 = 1 << 8;
    pub const SOFT_TAKEOVER: u32 = 1 << 9;
    pub const SCRIPT: u32 = 1 << 10;
    pub const FOURTEEN_MSB: u32 = 1 << 11;
    pub const FOURTEEN_LSB: u32 = 1 << 12;
    pub const SPREAD64: u32 = 1 << 13;
    pub const HERC_JOG_FAST: u32 = 1 << 14;

    pub fn parse(name: &str) -> u32 {
        match name.to_ascii_lowercase().as_str() {
            "invert" => INVERT,
            "rot64" => ROT64,
            "rot64inv" => ROT64_INV,
            "rot64fast" => ROT64_FAST,
            "diff" => DIFF,
            "button" => BUTTON,
            "switch" => SWITCH,
            "hercjog" => HERC_JOG,
            "hercjogfast" => HERC_JOG_FAST,
            "spread64" => SPREAD64,
            "selectknob" => SELECT_KNOB,
            "soft-takeover" => SOFT_TAKEOVER,
            "script-binding" => SCRIPT,
            "fourteen-bit-msb" => FOURTEEN_MSB,
            "fourteen-bit-lsb" => FOURTEEN_LSB,
            _ => 0,
        }
    }
}

/// A MIDI message's mapping key: the status byte, and the second byte only for messages where
/// it names the control (note, CC, poly pressure, song select); 0xFF otherwise.
pub fn midi_key(status: u8, control: u8) -> u16 {
    let control = if two_byte(status) { control } else { 0xFF };
    u16::from(status) | (u16::from(control) << 8)
}

/// Whether a message's second byte names a control rather than carrying the value.
pub fn two_byte(status: u8) -> bool {
    let op = if status & 0xF0 == 0xF0 { status } else { status & 0xF0 };
    matches!(op, 0x80 | 0x90 | 0xA0 | 0xB0 | 0xF3)
}

/// `<control>`: a MIDI message mapped to a control, or to a script function (`key` is then
/// the function's name, or any JS expression giving a function).
#[derive(Clone, Debug)]
pub struct Input {
    pub key: u16,
    pub status: u8,
    pub midino: u8,
    pub group: String,
    pub item: String,
    pub options: u32,
    pub description: String,
}

/// `<output>`: a control's value lighting an LED.
#[derive(Clone, Debug)]
pub struct Output {
    pub group: String,
    pub item: String,
    pub status: u8,
    pub midino: u8,
    pub on: u8,
    pub off: u8,
    pub min: f64,
    pub max: f64,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct ScriptFile {
    pub filename: String,
    pub prefix: String,
    /// Found next to the mapping, or in the system folder; None: missing.
    pub path: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    Real(f64),
    Enum(String),
}

#[derive(Clone, Debug)]
pub enum SettingKind {
    Bool,
    Int { min: i64, max: i64, step: i64 },
    Real { min: f64, max: f64, step: f64, precision: u32 },
    /// Values with their labels.
    Enum(Vec<(String, String)>),
}

/// `<settings><option>`: a choice the mapping offers (`engine.getSetting`).
#[derive(Clone, Debug)]
pub struct Setting {
    pub variable: String,
    pub label: String,
    pub description: String,
    pub kind: SettingKind,
    pub default: SettingValue,
}

/// `<devices><product>`: a USB device the mapping is for (HID and bulk mappings).
#[derive(Clone, Debug, Default)]
pub struct Product {
    pub protocol: String,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub usage_page: Option<u16>,
    pub usage: Option<u16>,
    pub interface_number: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct Mapping {
    pub path: PathBuf,
    pub protocol: Protocol,
    pub name: String,
    pub author: String,
    pub description: String,
    pub forums: String,
    pub manual: String,
    pub wiki: String,
    pub mixxx_version: String,
    pub schema_version: String,
    pub device_id: String,
    pub products: Vec<Product>,
    pub script_files: Vec<ScriptFile>,
    pub settings: Vec<Setting>,
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
}

/// Qt's `toInt(&ok, 0)`: `0x` hex, a leading `0` octal, else decimal.
pub fn parse_int(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if s.len() > 1 && s.starts_with('0') {
        i64::from_str_radix(&s[1..], 8).ok()?
    } else {
        s.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

fn byte(s: Option<&str>) -> Option<u8> {
    // Qt stores the int into an unsigned char: out-of-range values wrap.
    s.and_then(parse_int).map(|v| v as u8)
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

fn text<'a>(n: roxmltree::Node<'a, '_>, name: &str) -> &'a str {
    child(n, name).and_then(|c| c.text()).unwrap_or("")
}

/// All text inside an element (Qt's `QDomElement::text()`).
fn all_text(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect()
}

fn child_text(n: roxmltree::Node, name: &str) -> String {
    child(n, name).map(all_text).unwrap_or_default()
}

impl Mapping {
    /// A mapping with nothing in it, for a controller none is made for.
    pub fn blank() -> Mapping {
        Mapping {
            path: PathBuf::new(),
            protocol: Protocol::Midi,
            name: String::new(),
            author: String::new(),
            description: String::new(),
            forums: String::new(),
            manual: String::new(),
            wiki: String::new(),
            mixxx_version: String::new(),
            schema_version: String::new(),
            device_id: String::new(),
            products: Vec::new(),
            script_files: Vec::new(),
            settings: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }

    /// Read a mapping. Script files are looked up next to it, then in `system_dir`.
    pub fn load(path: &Path, system_dir: &Path) -> Result<Mapping, String> {
        let protocol = Protocol::of(path).ok_or_else(|| format!("{}: not a controller mapping", path.display()))?;
        let xml = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&xml, path, protocol, system_dir)
    }

    pub fn parse(xml: &str, path: &Path, protocol: Protocol, system_dir: &Path) -> Result<Mapping, String> {
        // Some mappings carry a BOM or a DOCTYPE; roxmltree wants neither in the way.
        let xml = xml.trim_start_matches('\u{feff}');
        let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(xml, opts).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = doc.root_element();
        let controller = child(root, "controller").ok_or_else(|| format!("{}: no <controller>", path.display()))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let find = |name: &str| -> Option<PathBuf> {
            [dir.join(name), system_dir.join(name)].into_iter().find(|p| p.is_file())
        };

        let mut m = Mapping {
            path: path.to_path_buf(),
            protocol,
            name: String::new(),
            author: String::new(),
            description: String::new(),
            forums: String::new(),
            manual: String::new(),
            wiki: String::new(),
            mixxx_version: root.attribute("mixxxVersion").unwrap_or("").to_string(),
            schema_version: root.attribute("schemaVersion").unwrap_or("").to_string(),
            device_id: controller.attribute("id").unwrap_or("").to_string(),
            products: Vec::new(),
            script_files: vec![ScriptFile { filename: COMMON_SCRIPT.into(), prefix: String::new(), path: find(COMMON_SCRIPT) }],
            settings: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
        };
        if let Some(info) = child(root, "info") {
            m.name = child_text(info, "name").trim().to_string();
            m.author = child_text(info, "author").trim().to_string();
            m.description = child_text(info, "description").trim().to_string();
            m.forums = child_text(info, "forums").trim().to_string();
            m.manual = child_text(info, "manual").trim().to_string();
            m.wiki = child_text(info, "wiki").trim().to_string();
            if let Some(devices) = child(info, "devices") {
                for p in devices.children().filter(|c| c.has_tag_name("product")) {
                    let num = |a: &str| p.attribute(a).and_then(parse_int);
                    m.products.push(Product {
                        protocol: p.attribute("protocol").unwrap_or("").to_string(),
                        vendor_id: num("vendor_id").map(|v| v as u16),
                        product_id: num("product_id").map(|v| v as u16),
                        usage_page: num("usage_page").map(|v| v as u16),
                        usage: num("usage").map(|v| v as u16),
                        interface_number: num("interface_number").map(|v| v as i32),
                    });
                }
            }
        }
        if m.name.is_empty() {
            m.name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").split('.').next().unwrap_or("").to_string();
        }
        if let Some(settings) = child(root, "settings") {
            parse_settings(settings, &mut m.settings);
        }
        if let Some(files) = child(controller, "scriptfiles") {
            for f in files.children().filter(|c| c.has_tag_name("file")) {
                let filename = f.attribute("filename").unwrap_or("").to_string();
                let path = if filename.is_empty() { None } else { find(&filename) };
                m.script_files.push(ScriptFile { prefix: f.attribute("functionprefix").unwrap_or("").to_string(), filename, path });
            }
        }
        if let Some(controls) = child(controller, "controls") {
            for c in controls.children().filter(|c| c.has_tag_name("control")) {
                let status = byte(child(c, "status").and_then(|n| n.text())).unwrap_or(0);
                let midino = byte(child(c, "midino").and_then(|n| n.text())).unwrap_or(0);
                let mut options = 0;
                if let Some(o) = child(c, "options") {
                    for e in o.children().filter(|e| e.is_element()) {
                        options |= opt::parse(e.tag_name().name());
                    }
                }
                m.inputs.push(Input {
                    key: midi_key(status, midino),
                    status,
                    midino,
                    group: child(c, "group").map(all_text).unwrap_or_default().trim().to_string(),
                    item: child(c, "key").map(all_text).unwrap_or_default().trim().to_string(),
                    options,
                    description: text(c, "description").to_string(),
                });
            }
        }
        if let Some(outputs) = child(controller, "outputs") {
            for o in outputs.children().filter(|c| c.has_tag_name("output")) {
                let t = |n: &str| child(o, n).and_then(|c| c.text());
                let real = |n: &str| t(n).and_then(|s| s.trim().parse::<f64>().ok());
                m.outputs.push(Output {
                    group: t("group").unwrap_or("").trim().to_string(),
                    item: t("key").unwrap_or("").trim().to_string(),
                    status: byte(t("status")).unwrap_or(0),
                    midino: byte(t("midino")).unwrap_or(0),
                    on: byte(t("on")).unwrap_or(0x7F),
                    off: byte(t("off")).unwrap_or(0x00),
                    min: real("minimum").unwrap_or(0.0),
                    max: real("maximum").unwrap_or(1.0),
                    description: t("description").unwrap_or("").to_string(),
                });
            }
        }
        Ok(m)
    }

    /// Scripts the mapping names that are not there.
    pub fn missing_scripts(&self) -> Vec<&str> {
        self.script_files.iter().filter(|f| f.path.is_none()).map(|f| f.filename.as_str()).collect()
    }
}

fn parse_settings(n: roxmltree::Node, out: &mut Vec<Setting>) {
    for e in n.children().filter(|c| c.is_element()) {
        match e.tag_name().name().to_ascii_lowercase().as_str() {
            "option" => {
                if let Some(s) = parse_setting(e) {
                    if !out.iter().any(|o| o.variable == s.variable) {
                        out.push(s);
                    }
                }
            }
            "row" | "group" => parse_settings(e, out),
            _ => {}
        }
    }
}

fn parse_setting(e: roxmltree::Node) -> Option<Setting> {
    let variable = e.attribute("variable")?.trim().to_string();
    if variable.is_empty() {
        return None;
    }
    let label = e.attribute("label").map(|l| l.trim().to_string()).unwrap_or_else(|| variable.clone());
    let description = child(e, "description").map(all_text).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let attr = |a: &str| e.attribute(a);
    let ty = attr("type")?.to_ascii_lowercase();
    let (kind, default) = match ty.as_str() {
        "boolean" => (SettingKind::Bool, SettingValue::Bool(attr("default").is_some_and(|d| d.trim().eq_ignore_ascii_case("true")))),
        "integer" => {
            let p = |a: &str, d: i64| attr(a).and_then(|s| s.trim().parse().ok()).unwrap_or(d);
            let (min, max, step) = (p("min", i64::from(i32::MIN)), p("max", i64::from(i32::MAX)), p("step", 1));
            (SettingKind::Int { min, max, step }, SettingValue::Int(p("default", 0).clamp(min, max)))
        }
        "real" | "double" => {
            let p = |a: &str, d: f64| attr(a).and_then(|s| s.trim().parse().ok()).unwrap_or(d);
            let (min, max, step) = (p("min", f64::MIN), p("max", f64::MAX), p("step", 1.0));
            let precision = attr("precision").and_then(|s| s.trim().parse().ok()).unwrap_or(2);
            (SettingKind::Real { min, max, step, precision }, SettingValue::Real(p("default", 0.0).clamp(min, max)))
        }
        "enum" => {
            let mut values = Vec::new();
            let mut default = 0;
            for (i, v) in e.children().filter(|c| c.has_tag_name("value")).enumerate() {
                let val = all_text(v);
                if v.attribute("default").is_some() {
                    default = i;
                }
                let label = v.attribute("label").map(str::to_string).unwrap_or_else(|| val.clone());
                values.push((val, label));
            }
            let d = values.get(default)?.0.clone();
            (SettingKind::Enum(values), SettingValue::Enum(d))
        }
        _ => return None,
    };
    Some(Setting { variable, label, description, kind, default })
}

/// Every mapping in a folder, sorted by name; files that do not parse are returned as errors.
pub fn scan(dir: &Path, system_dir: &Path) -> (Vec<Mapping>, Vec<String>) {
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return (ok, bad) };
    let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| Protocol::of(p).is_some()).collect();
    paths.sort();
    for p in paths {
        match Mapping::load(&p, system_dir) {
            Ok(m) => ok.push(m),
            Err(e) => bad.push(e),
        }
    }
    ok.sort_by_key(|m| m.name.to_lowercase());
    (ok, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_int_parsing() {
        assert_eq!(parse_int("0x90"), Some(0x90));
        assert_eq!(parse_int(" 144 "), Some(144));
        assert_eq!(parse_int("010"), Some(8));
        assert_eq!(parse_int("0"), Some(0));
        assert_eq!(parse_int("x"), None);
    }

    #[test]
    fn keys_drop_the_value_byte() {
        assert_eq!(midi_key(0x90, 0x10), 0x1090);
        // Pitch bend: the second byte is data.
        assert_eq!(midi_key(0xE0, 0x10), 0xFFE0);
        assert_eq!(midi_key(0xF0, 0x00), 0xFFF0);
    }
}

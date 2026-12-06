//! Parse ANLZ files with rekordcrate: `cargo run --example parse_anlz -- FILE...`
use binrw::BinRead;
fn main() {
    for p in std::env::args().skip(1) {
        let b = std::fs::read(&p).unwrap();
        match rekordcrate::anlz::ANLZ::read(&mut std::io::Cursor::new(&b)) {
            Ok(a) => println!("ok {} sections  {p}", a.sections.len()),
            Err(e) => println!("ERR {p}: {}", e.to_string().lines().next().unwrap_or("")),
        }
    }
}

//! Research helper: run one SQL query on a device's `exportLibrary.db` (read only) and print
//! the rows tab-separated.
//!
//! `cargo run --release -p rekordcraft-core --example query_onelib -- <exportLibrary.db> "<sql>"`

fn main() {
    let path = std::env::args().nth(1).expect("path to exportLibrary.db");
    let sql = std::env::args().nth(2).expect("sql");
    let c = rekordcraft_core::onelib::open(std::path::Path::new(&path)).unwrap();
    let mut st = c.prepare(&sql).unwrap();
    let n = st.column_count();
    let mut rows = st.query([]).unwrap();
    while let Some(r) = rows.next().unwrap() {
        let cells: Vec<String> = (0..n)
            .map(|i| match r.get_ref(i).unwrap() {
                rusqlite::types::ValueRef::Null => "NULL".into(),
                rusqlite::types::ValueRef::Integer(v) => v.to_string(),
                rusqlite::types::ValueRef::Real(v) => v.to_string(),
                rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                rusqlite::types::ValueRef::Blob(b) => format!("<{} bytes>", b.len()),
            })
            .collect();
        println!("{}", cells.join("\t"));
    }
}

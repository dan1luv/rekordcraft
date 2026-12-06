//! Read an export.pdb with rekordcrate (independent parser) and print every row:
//! `cargo run --example dump_pdb -- /Volumes/USB/PIONEER/rekordbox/export.pdb`
use binrw::BinRead;
use rekordcrate::pdb::Header;

fn main() {
    let path = std::env::args().nth(1).expect("path to export.pdb");
    let mut f = std::fs::File::open(path).unwrap();
    let header = Header::read(&mut f).unwrap();
    for table in &header.tables {
        let pages = header.read_pages(&mut f, binrw::Endian::Little, (&table.first_page, &table.last_page)).unwrap();
        let rows: Vec<String> = pages
            .iter()
            .flat_map(|p| p.row_groups.iter())
            .flat_map(|g| g.present_rows().map(|r| format!("{r:?}")))
            .collect();
        println!("{:?}: {} rows", table.page_type, rows.len());
        for r in rows.iter().filter(|_| !matches!(table.page_type, rekordcrate::pdb::PageType::Columns | rekordcrate::pdb::PageType::Colors)) {
            println!("    {}", &r[..r.len().min(400)]);
        }
    }
}

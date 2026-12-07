//! Windows: put the app icon and version into the .exe.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/rekordcraft.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/rekordcraft.ico");
        res.set("ProductName", "rekordcraft");
        res.set("FileDescription", "rekordcraft");
        if let Err(e) = res.compile() {
            println!("cargo:warning=no icon in the .exe: {e}");
        }
    }
}

fn main() {
    // Tempel ikon ke screenview.exe (hanya saat target Windows).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Screen Viewer");
        res.set("FileDescription", "Screen Viewer");
        res.compile().expect("gagal pasang ikon");
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
}

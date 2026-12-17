fn main() {
    let ico = "assets/CodeStudio.ico";
    println!("cargo:rerun-if-changed={ico}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && std::path::Path::new(ico).is_file() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico);
        res.set("ProductName", "ALSAMI AI Code Studio");
        res.set("FileDescription", "ALSAMI AI Code Studio");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
}

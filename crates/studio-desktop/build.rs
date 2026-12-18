fn main() {
    // The Studio's release number lives in app/desktop/CodeStudio.csproj (the installer and the
    // update channel use it). Zahra's copy has no csproj and keeps the crate version.
    let csproj = "../../../desktop/CodeStudio.csproj";
    println!("cargo:rerun-if-changed={csproj}");
    if let Ok(text) = std::fs::read_to_string(csproj)
        && let Some(v) = text.split("<Version>").nth(1).and_then(|r| r.split("</Version>").next())
        && v.split('.').count() == 3 && v.split('.').all(|p| p.parse::<u32>().is_ok())
    {
        println!("cargo:rustc-env=STUDIO_VERSION={v}");
    }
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

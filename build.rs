fn main() {
    // Build scripts run on the host; check the target so cross builds skip this.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set("CompanyName", "Yuvanmytri Tech labs")
            .set("ProductName", "SkyDial")
            .set("FileDescription", "SkyDial world clock")
            .set("LegalCopyright", "Copyright © 2026 Yuvanmytri Tech labs")
            .set("OriginalFilename", "skydial.exe");
        // FileVersion/ProductVersion default to CARGO_PKG_VERSION.
        if let Err(e) = res.compile() {
            println!("cargo:warning=version resource not embedded: {e}");
        }
    }
}

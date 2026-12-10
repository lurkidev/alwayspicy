fn main() {
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() != Some(std::ffi::OsStr::new("windows")) {
        return;
    }

    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/always-spicy.ico")
        .set_manifest_file("app.manifest")
        .set("FileDescription", "Always Spicy")
        .set("ProductName", "Always Spicy")
        .set("CompanyName", "Always Spicy")
        .set(
            "LegalCopyright",
            "Copyright (c) 2026 Always Spicy contributors",
        )
        .set("OriginalFilename", "AlwaysSpicy.exe")
        .set("FileVersion", "1.2.0.0")
        .set("ProductVersion", "1.2.0.0");
    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resources: {err}");
    }
    println!("cargo:rerun-if-changed=assets/always-spicy.ico");
    println!("cargo:rerun-if-changed=app.manifest");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon/tianruo-ocr.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon/tianruo-ocr.ico");
    res.set("ProductName", "天若 OCR");
    res.set("FileDescription", "天若 OCR");
    res.set("OriginalFilename", "tianruo-desktop.exe");
    res.set("LegalCopyright", "Copyright (C) Tianruo OCR contributors");
    res.set_language(0x0804);
    res.compile()
        .expect("failed to compile Tianruo OCR Windows resources");
}

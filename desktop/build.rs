fn main() {
    println!("cargo:rerun-if-changed=app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("app.ico").set("ProductName", "Kodescape Shell").set("FileDescription", "Kodescape Shell").set("LegalCopyright", "Copyright 2026 Fazley Rabbi. Apache License 2.0");
    r.compile().expect("the icon and version get into the program");
}

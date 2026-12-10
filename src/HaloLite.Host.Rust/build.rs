fn main() {
    println!("cargo:rerun-if-changed=../../assets/HaloLite.ico");
    let mut res = winres::WindowsResource::new();
    res.set_icon("../../assets/HaloLite.ico");
    res.set("ProductName", "HaloLite");
    res.set("FileDescription", "HaloLite Background Host (Rust)");
    res.set("LegalCopyright", "MIT License");
    if let Err(e) = res.compile() {
        eprintln!("winres warning: {e}");
    }
}

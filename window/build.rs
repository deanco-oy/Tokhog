//! Gives the Windows program its icon, name and version, as Explorer and the
//! security warnings of Windows show them.

fn main() {
    println!("cargo::rerun-if-changed=icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("icon.ico")
        .set("ProductName", "Tokhog")
        .set("FileDescription", "Tokhog")
        .set("OriginalFilename", "Tokhog.exe")
        .set("LegalCopyright", "MIT licence");
    resource
        .compile()
        .expect("the Windows resources to compile");
}

//! Embeds the icon and version metadata into `IceHub.exe`.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "IceHub")
        .set("FileDescription", "IceHub")
        .set("CompanyName", "IceOrange")
        .set("LegalCopyright", "Copyright (c) IceOrange. GPL-3.0-only.")
        .compile()
}

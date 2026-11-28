//! Windows: puts the app icon and version details into archivecraft.exe, so Explorer, the taskbar
//! and the Start menu show ArchiveCraft's icon. Nothing happens for other targets.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/archivecraft.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/archivecraft.ico");
    res.set("ProductName", "ArchiveCraft");
    res.set("FileDescription", "ArchiveCraft archive manager");
    res.set("CompanyName", "ArchiveCraft contributors");
    if let Err(e) = res.compile() {
        panic!("could not embed the Windows icon: {e}");
    }
}

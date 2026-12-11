//! Windows: embeds the icon (resource id 1, which GPUI also loads for the
//! window and the taskbar) and the version information into `brisa.exe`.
//! Other platforms: nothing to do.

fn main() {
    println!("cargo:rerun-if-changed=../packaging/icons/brisa.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../packaging/icons/brisa.ico")
        .set("ProductName", "Brisa")
        .set("FileDescription", "Brisa – a personal news reader");
    if let Err(err) = res.compile() {
        panic!("Windows resources: {err}");
    }
}

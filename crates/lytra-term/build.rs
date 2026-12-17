//! Embeds the app icon in the Windows executable (Explorer, Start menu,
//! taskbar). The window takes it from there too (see `app.rs`).

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/lytra-term.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        // Resource id 1: `app.rs` loads the window icon by this number.
        res.set_icon_with_id("../../assets/icon/lytra-term.ico", "1");
        if let Err(err) = res.compile() {
            // A missing resource compiler only costs the icon, not the build.
            println!("cargo:warning=could not embed the icon: {err}");
        }
    }
}

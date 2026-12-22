//! Embeds the app icon in the Windows executable (Explorer, Start menu,
//! taskbar), where the window takes it from too (see `app.rs`), and the
//! documentation in every one (see `docs.rs`).

use std::path::{Path, PathBuf};
use std::{env, fs, io};

/// The built documentation: `pnpm build` in `docs/site`.
const DOCS: &str = "../../docs/site/dist";

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/lytra-term.ico");
    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        // Resource id 1: `app.rs` loads the window icon by this number.
        res.set_icon_with_id("../../assets/icon/lytra-term.ico", "1");
        if let Err(err) = res.compile() {
            // A missing resource compiler only costs the icon, not the build.
            println!("cargo:warning=could not embed the icon: {err}");
        }
    }
    embed_docs().expect("could not embed the documentation");
}

/// Writes the list of files of the documentation that `docs.rs` includes. It
/// is empty until the documentation is built, which takes Node and pnpm: the
/// app builds without them, and does not offer what it does not have.
fn embed_docs() -> io::Result<()> {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join(DOCS);
    // Cargo runs this every time for a folder that is not there, and would
    // not tell when it appears if it was not asked to look.
    fs::create_dir_all(&root)?;
    println!("cargo:rerun-if-changed={DOCS}");

    let mut files = Vec::new();
    list(&root, &mut files)?;
    files.sort();
    let mut code = String::from("&[\n");
    for file in files {
        let name = file.strip_prefix(&root).expect("inside").to_string_lossy().replace('\\', "/");
        code += &format!("    ({name:?}, include_bytes!({:?})),\n", file.to_string_lossy());
    }
    code += "]\n";
    fs::write(Path::new(&env::var("OUT_DIR").expect("set by cargo")).join("docs.rs"), code)
}

fn list(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() { list(&path, files)? } else { files.push(path) }
    }
    Ok(())
}

//! What the command line asks for: `--new-tab <folder>` or
//! `--new-window <folder>`, as in the menu the installer adds to Explorer.

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// Open a tab in a window that is already there, if any.
    pub in_tab: bool,
    /// Where the first shell starts.
    pub folder: Option<PathBuf>,
}

impl Launch {
    /// Reads the arguments, without the program's name. What it does not
    /// know is ignored: a terminal that opens beats an error nobody sees.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut launch = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--new-tab") => launch.in_tab = true,
                Some("--new-window") => launch.in_tab = false,
                _ => {
                    log::warn!("unknown argument: {}", arg.display());
                    continue;
                }
            }
            launch.folder = args.next().and_then(folder);
        }
        launch
    }
}

/// The folder in an argument, as an absolute path.
fn folder(arg: OsString) -> Option<PathBuf> {
    // Explorer fills in `"%V"`. For a drive that is `"C:\"`, where `\"` reads
    // as a quote that belongs to the text: `C:"`, perhaps with a space after.
    // No path has a quote, so it ends there.
    let path = match arg.to_str().and_then(|text| text.split_once('"')) {
        Some((drive, _)) => PathBuf::from(format!("{drive}\\")),
        None => PathBuf::from(arg),
    };
    std::path::absolute(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Launch {
        Launch::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn reads_where_to_open() {
        let here = std::env::current_dir().expect("current folder");
        let arg = here.to_str().expect("UTF-8 path");
        assert_eq!(parse(&[]), Launch::default());
        let tab = Launch { in_tab: true, folder: Some(here.clone()) };
        assert_eq!(parse(&["--new-tab", arg]), tab);
        assert_eq!(parse(&["--what", "--new-tab", arg]), tab, "unknown ones are ignored");
        let window = Launch { in_tab: false, folder: Some(here.clone()) };
        assert_eq!(parse(&["--new-window", arg]), window);
        assert_eq!(parse(&["--new-tab"]), Launch { in_tab: true, folder: None });
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_from_explorer_loses_the_stray_quote() {
        for arg in ["C:\"", "C:\" "] {
            assert_eq!(parse(&["--new-tab", arg]).folder, Some(PathBuf::from("C:\\")));
        }
    }
}

//! Opening things outside the app: the settings file in an editor, web
//! links in the browser.

use std::path::Path;
use std::process::Command;

use lytra_term_config::Config;

/// Opens the config file in an editor, writing one with every setting
/// listed first if there is none. Runs on its own thread: finding the
/// editor may take a moment and must not stall the window.
pub fn open() {
    let Some(path) = Config::default_path() else {
        log::warn!("this system has no config folder");
        return;
    };
    let spawned = std::thread::Builder::new().name("open-settings".into()).spawn(move || {
        if let Err(err) = Config::create_if_missing(&path) {
            log::warn!("could not write {}: {err}", path.display());
            return;
        }
        if let Err(err) = editor_command(&path).spawn() {
            log::warn!("could not open {}: {err}", path.display());
        }
    });
    if let Err(err) = spawned {
        log::warn!("could not open the settings: {err}");
    }
}

/// The program that opens `path` for editing.
#[cfg(windows)]
fn editor_command(path: &Path) -> Command {
    // With an editor set up for .toml files (VS Code, Notepad++...), that
    // one; otherwise Notepad, rather than Windows' "how to open" question.
    let program = if has_toml_editor() { "explorer.exe" } else { "notepad.exe" };
    let mut command = Command::new(program);
    command.arg(path);
    command
}

/// Whether .toml files open in some program by default: one set system-wide
/// (`assoc`) or picked by the user with "Always use this app". Programs that
/// only offer themselves under "Open with" (VS Code does) do not count:
/// Windows would still ask.
#[cfg(windows)]
fn has_toml_editor() -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    /// Keeps these commands from flashing a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let succeeds = |program: &str, args: &[&str]| {
        Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .is_ok_and(|status| status.success())
    };
    succeeds("cmd", &["/c", "assoc", ".toml"])
        || succeeds(
            "reg",
            &[
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.toml\UserChoice",
            ],
        )
}

#[cfg(target_os = "macos")]
fn editor_command(path: &Path) -> Command {
    // -t: the default text editor.
    let mut command = Command::new("open");
    command.arg("-t").arg(path);
    command
}

#[cfg(not(any(windows, target_os = "macos")))]
fn editor_command(path: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(path);
    command
}

/// Whether `target` is an address for the browser or the mail program, the
/// only links opened outside the app.
pub fn is_web_address(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    ["https://", "http://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme))
}

/// Opens a web address in the default browser. Anything else is refused:
/// a link in a file must not run programs.
pub fn open_url(url: &str) {
    if !is_web_address(url) {
        log::warn!("not opening {url}: not a web address");
        return;
    }
    if let Err(err) = url_command(url).spawn() {
        log::warn!("could not open {url}: {err}");
    }
}

/// The program that opens `url`; no shell in between, so nothing in the
/// address is read as a command.
#[cfg(windows)]
fn url_command(url: &str) -> Command {
    let mut command = Command::new("rundll32.exe");
    command.arg("url.dll,FileProtocolHandler").arg(url);
    command
}

#[cfg(target_os = "macos")]
fn url_command(url: &str) -> Command {
    let mut command = Command::new("open");
    command.arg(url);
    command
}

#[cfg(not(any(windows, target_os = "macos")))]
fn url_command(url: &str) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(url);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_leave_the_app() {
        assert!(is_web_address("https://github.com"));
        assert!(is_web_address("MAILTO:a@b.c"));
        assert!(!is_web_address("docs/README.md"));
        assert!(!is_web_address("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_web_address("javascript:alert(1)"));
    }
}

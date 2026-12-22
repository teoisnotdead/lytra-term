//! Shell integration: a small script Lytra Term injects into the shell so the
//! terminal knows where each command block starts and how it ended.
//!
//! The shell tags every prompt header with an OSC 8 hyperlink whose URI is
//! `lytra-term:block?s=<0|1|->&d=<ms>`, plus `&t=1` on the first character
//! (`&t=1&r=1` in Zsh, see [`BlockMark::repainted`]). Because the tag is stored in the grid
//! cells, block boundaries move with the text when it scrolls or reflows,
//! with no bookkeeping of line numbers on our side.

use std::io;
use std::path::{Path, PathBuf};

use lytra_term_core::{BlockStatus, BlockView};

use crate::ShellCommand;

const POWERSHELL_SCRIPT: &str = include_str!("integration/lytra-term.ps1");
const BASH_SCRIPT: &str = include_str!("integration/lytra-term.bash");
const ZSH_SCRIPT: &str = include_str!("integration/lytra-term.zsh");

/// URI prefix of a block header tag.
pub(crate) const BLOCK_URI_PREFIX: &str = "lytra-term:block?";

/// Result of the command that ran *before* a header, as the shell reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct BlockMark {
    /// `None`: no command ran (empty line, Ctrl+C, first prompt).
    pub succeeded: Option<bool>,
    pub duration_ms: Option<u64>,
    /// This is the first character of the header.
    pub start: bool,
    /// The shell itself paints the header again when the width changes.
    pub repainted: bool,
}

/// Parses a header tag URI; `None` if it is not one of ours.
pub(crate) fn parse_block_uri(uri: &str) -> Option<BlockMark> {
    let query = uri.strip_prefix(BLOCK_URI_PREFIX)?;
    let mut mark = BlockMark::default();
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("s", "0")) => mark.succeeded = Some(true),
            Some(("s", "1")) => mark.succeeded = Some(false),
            Some(("d", ms)) => mark.duration_ms = ms.parse().ok(),
            Some(("t", "1")) => mark.start = true,
            Some(("r", "1")) => mark.repainted = true,
            _ => {}
        }
    }
    Some(mark)
}

impl ShellCommand {
    /// True for shells Lytra Term has an integration script for.
    pub fn supports_integration(&self) -> bool {
        match self.display_name().as_str() {
            "PowerShell" => true,
            // Not when it was asked to run something or to skip its files.
            "Bash" | "Zsh" => {
                self.args.iter().all(|arg| is_interactive_flag(arg) || is_login_flag(arg))
            }
            _ => false,
        }
    }

    /// Adds the integration script to the shell's arguments, if supported.
    /// The user's profile still loads first; the script only replaces the
    /// prompt.
    #[must_use]
    pub fn with_integration(mut self) -> Self {
        if !self.supports_integration() {
            return self;
        }
        // Like the terminals people know: Git Bash and the Mac's start login
        // shells, the ones on Linux do not.
        let login = cfg!(any(windows, target_os = "macos"))
            || self.args.iter().any(|arg| is_login_flag(arg));
        let added = match self.display_name().as_str() {
            "Bash" => self.integrate_bash(login),
            "Zsh" => self.integrate_zsh(login),
            _ => {
                self.args.push("-NoExit".into());
                self.args.push("-EncodedCommand".into());
                self.args.push(powershell_encoded_command(POWERSHELL_SCRIPT));
                Ok(())
            }
        };
        if let Err(err) = added {
            log::error!("no shell integration: could not write its script: {err}");
        }
        self
    }

    fn integrate_bash(&mut self, login: bool) -> io::Result<()> {
        let path = write_bash_script(login)?;
        self.args = vec!["--rcfile".into(), path, "-i".into()];
        Ok(())
    }

    /// Zsh has no `--rcfile`: it reads its files from `$ZDOTDIR`.
    fn integrate_zsh(&mut self, login: bool) -> io::Result<()> {
        let dir = write_zsh_files()?;
        self.args = vec![if login { "-il" } else { "-i" }.into()];
        // The script gives the user's own back.
        if let Ok(theirs) = std::env::var("ZDOTDIR") {
            self.env.push(("LYTRA_TERM_ZDOTDIR".into(), theirs));
        }
        self.env.push(("ZDOTDIR".into(), dir));
        if cfg!(windows) {
            // Else MSYS2's /etc/profile leaves the tab's folder for the home.
            self.env.push(("CHERE_INVOKING".into(), "1".into()));
        }
        Ok(())
    }
}

fn is_interactive_flag(arg: &str) -> bool {
    arg == "-i"
}

fn is_login_flag(arg: &str) -> bool {
    matches!(arg, "--login" | "-l" | "-li" | "-il")
}

/// Bash only takes the script as a file. Returns its path as Bash reads it.
fn write_bash_script(login: bool) -> io::Result<String> {
    let dir = scripts_dir()?;
    let name = if login { "login.bash" } else { "interactive.bash" };
    let path = dir.join(name);
    write_if_changed(&path, &bash_script(login))?;
    Ok(shell_path(path))
}

/// Writes the folder that takes the place of the user's `ZDOTDIR`. Returns
/// its path as Zsh reads it.
fn write_zsh_files() -> io::Result<String> {
    let dir = scripts_dir()?.join("zsh");
    write_if_changed(&dir.join("lytra-term.zsh"), &ZSH_SCRIPT.replace("\r\n", "\n"))?;
    for step in ["zshenv", "zprofile", "zshrc"] {
        let text = format!("__lytra_term_step={step}\n. \"$ZDOTDIR/lytra-term.zsh\"\n");
        write_if_changed(&dir.join(format!(".{step}")), &text)?;
    }
    Ok(shell_path(dir))
}

fn scripts_dir() -> io::Result<PathBuf> {
    dirs::cache_dir()
        .map(|dir| dir.join("lytra-term"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no cache folder"))
}

fn shell_path(path: PathBuf) -> String {
    let path = path.to_string_lossy().into_owned();
    if cfg!(windows) { path.replace('\\', "/") } else { path }
}

fn bash_script(login: bool) -> String {
    // Git may have checked the script out with Windows line endings.
    let script = BASH_SCRIPT.replace("\r\n", "\n");
    if login { format!("__lytra_term_login=1\n{script}") } else { script }
}

/// Other tabs may be reading the file: it is left alone when it is the same.
fn write_if_changed(path: &Path, text: &str) -> io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

/// `-EncodedCommand` takes base64 of the script's UTF-16LE bytes. This avoids
/// any quoting problem on the command line.
fn powershell_encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64(&bytes)
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Turns the header tags found in the grid into blocks. `headers` holds
/// `(grid line, mark)` sorted top to bottom; `last_line` is the grid's last
/// line and `display_offset` converts grid lines to viewport rows.
///
/// A header's mark describes the command *before* it, so each block takes
/// its status from the next header. The prompt prints a blank line before
/// every header but the first; that line belongs to neither block.
pub(crate) fn assemble_blocks(
    headers: &[(i32, BlockMark)],
    last_line: i32,
    display_offset: i32,
) -> Vec<BlockView> {
    headers
        .iter()
        .enumerate()
        .map(|(i, &(line, _))| {
            let next = headers.get(i + 1);
            let status = match next.map(|(_, mark)| mark.succeeded) {
                None => BlockStatus::Open,
                Some(None) => BlockStatus::Empty,
                Some(Some(true)) => BlockStatus::Succeeded,
                Some(Some(false)) => BlockStatus::Failed,
            };
            let bottom = next.map_or(last_line, |(next_line, _)| next_line - 2).max(line);
            BlockView {
                top: line + display_offset,
                bottom: bottom + display_offset,
                status,
                duration_ms: next.and_then(|(_, mark)| mark.duration_ms),
                header_rows: 1,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        let cases =
            [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")];
        for (input, expected) in cases {
            assert_eq!(base64(input.as_bytes()), expected);
        }
    }

    #[test]
    fn encoded_command_is_utf16le() {
        // "a" -> [0x61, 0x00]
        assert_eq!(powershell_encoded_command("a"), "YQA=");
    }

    #[test]
    fn parses_block_uris() {
        let mark = parse_block_uri("lytra-term:block?s=1&d=117");
        let expected =
            BlockMark { succeeded: Some(false), duration_ms: Some(117), ..Default::default() };
        assert_eq!(mark, Some(expected));
        let start = parse_block_uri("lytra-term:block?s=1&d=117&t=1");
        assert_eq!(start, Some(BlockMark { start: true, ..expected }));
        let zsh = parse_block_uri("lytra-term:block?s=1&d=117&t=1&r=1");
        assert_eq!(zsh, Some(BlockMark { start: true, repainted: true, ..expected }));
        assert_eq!(parse_block_uri("lytra-term:block?s=-"), Some(BlockMark::default()));
        assert_eq!(parse_block_uri("https://example.com"), None);
    }

    #[test]
    fn blocks_take_status_from_the_next_header() {
        let mark = |ok, ms| BlockMark {
            succeeded: Some(ok),
            duration_ms: Some(ms),
            start: true,
            ..Default::default()
        };
        let (ok, failed) = (mark(true, 5), mark(false, 9));
        let headers = [(-3, BlockMark::default()), (2, ok), (6, failed)];
        let blocks = assemble_blocks(&headers, 9, 1);
        let summary: Vec<_> =
            blocks.iter().map(|b| (b.top, b.bottom, b.status, b.duration_ms)).collect();
        assert_eq!(
            summary,
            [
                (-2, 1, BlockStatus::Succeeded, Some(5)),
                (3, 5, BlockStatus::Failed, Some(9)),
                (7, 10, BlockStatus::Open, None),
            ]
        );
    }

    #[test]
    fn each_shell_gets_its_script() {
        let shell = |program: &str, args: &[&str]| {
            ShellCommand::new(program, args.iter().map(|arg| (*arg).to_owned()).collect())
        };
        let pwsh = shell("pwsh.exe", &["-NoLogo"]);
        let args = pwsh.with_integration().args;
        assert_eq!(&args[..3], ["-NoLogo", "-NoExit", "-EncodedCommand"]);
        assert!(shell("/bin/bash", &["--login", "-i"]).supports_integration());
        assert!(!shell("/bin/bash", &["-c", "top"]).supports_integration());
        assert!(!shell("/bin/zsh", &["-f"]).supports_integration());
        let zsh = shell("/bin/zsh", &["-l"]).with_integration();
        assert_eq!(zsh.args, ["-il"]);
        assert!(zsh.env.iter().any(|(name, _)| name == "ZDOTDIR"));
        assert!(shell("/usr/bin/fish", &[]).with_integration().args.is_empty());
        assert!(bash_script(true).starts_with("__lytra_term_login=1\n"));
        assert!(!bash_script(false).contains('\r'), "Bash would not read it");
    }
}

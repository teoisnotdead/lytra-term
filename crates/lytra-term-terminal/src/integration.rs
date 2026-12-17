//! Shell integration: a small script Lytra Term injects into the shell so the
//! terminal knows where each command block starts and how it ended.
//!
//! The shell tags every prompt header with an OSC 8 hyperlink whose URI is
//! `lytra-term:block?s=<0|1|->&d=<ms>`. Because the tag is stored in the grid
//! cells, block boundaries move with the text when it scrolls or reflows,
//! with no bookkeeping of line numbers on our side.

use lytra_term_core::{BlockStatus, BlockView};

use crate::ShellCommand;

const POWERSHELL_SCRIPT: &str = include_str!("integration/lytra-term.ps1");

/// URI prefix of a block header tag.
pub(crate) const BLOCK_URI_PREFIX: &str = "lytra-term:block?";

/// Result of the command that ran *before* a header, as the shell reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct BlockMark {
    /// `None`: no command ran (empty line, Ctrl+C, first prompt).
    pub succeeded: Option<bool>,
    pub duration_ms: Option<u64>,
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
            _ => {}
        }
    }
    Some(mark)
}

impl ShellCommand {
    /// True for shells Lytra Term has an integration script for.
    pub fn supports_integration(&self) -> bool {
        self.display_name() == "PowerShell"
    }

    /// Adds the integration script to the shell's arguments, if supported.
    /// The user's profile still loads first; the script only replaces the
    /// prompt.
    #[must_use]
    pub fn with_integration(mut self) -> Self {
        if self.supports_integration() {
            self.args.push("-NoExit".into());
            self.args.push("-EncodedCommand".into());
            self.args.push(powershell_encoded_command(POWERSHELL_SCRIPT));
        }
        self
    }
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
        assert_eq!(mark, Some(BlockMark { succeeded: Some(false), duration_ms: Some(117) }));
        assert_eq!(parse_block_uri("lytra-term:block?s=-"), Some(BlockMark::default()));
        assert_eq!(parse_block_uri("https://example.com"), None);
    }

    #[test]
    fn blocks_take_status_from_the_next_header() {
        let ok = BlockMark { succeeded: Some(true), duration_ms: Some(5) };
        let failed = BlockMark { succeeded: Some(false), duration_ms: Some(9) };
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
    fn integration_only_for_powershell() {
        let pwsh = ShellCommand { program: "pwsh.exe".into(), args: vec!["-NoLogo".into()] };
        let args = pwsh.with_integration().args;
        assert_eq!(&args[..3], ["-NoLogo", "-NoExit", "-EncodedCommand"]);
        let bash = ShellCommand { program: "/bin/bash".into(), args: Vec::new() };
        assert!(bash.with_integration().args.is_empty());
    }
}

//! Commands run from the input box, shared by all tabs.
//!
//! At startup it is filled from the shell's own history file: PowerShell's
//! (PSReadLine), which has no times, Bash's or Zsh's; and then from Lytra Term's own file, which records when
//! each command ran (`%APPDATA%\lytra-term\history.tsv`: `<unix seconds>\t<command>`
//! per line). Lytra Term does not write PSReadLine's file: PSReadLine records each
//! line Lytra Term sends to the prompt by itself.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use lytra_term_terminal::{ShellCommand, Syntax};

/// Most commands remembered.
const LIMIT: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub command: String,
    /// When it ran, in Unix seconds; `None` for PSReadLine's entries.
    pub time: Option<u64>,
}

#[derive(Debug, Default)]
pub struct History {
    /// Oldest first, no two equal commands in a row.
    entries: Vec<Entry>,
    /// Lytra Term's own file, appended to on every command.
    file: Option<PathBuf>,
}

impl History {
    /// Reads the shell's history file and Lytra Term's own, if there are any.
    pub fn load(shell: Option<&ShellCommand>, syntax: Syntax) -> Self {
        let mut history = Self::default();
        match syntax {
            Syntax::PowerShell => {
                let file = psreadline_file();
                if let Some(text) = file.and_then(|path| std::fs::read_to_string(path).ok()) {
                    history.extend_from_psreadline(&text);
                }
            }
            Syntax::Posix if shell.is_some_and(|shell| shell.display_name() == "Zsh") => {
                let dir = std::env::var_os("ZDOTDIR").map(PathBuf::from).or_else(dirs::home_dir);
                let file = dir.map(|dir| dir.join(".zsh_history"));
                if let Some(bytes) = file.and_then(|path| std::fs::read(path).ok()) {
                    history.extend_from_zsh(&bytes);
                }
            }
            Syntax::Posix => {
                let file = dirs::home_dir().map(|home| home.join(".bash_history"));
                // Any program may have written there: not always valid UTF-8.
                if let Some(text) = file.and_then(|path| std::fs::read(path).ok()) {
                    history.extend_from_bash(&String::from_utf8_lossy(&text));
                }
            }
        }
        let file = dirs::data_dir().map(|dir| dir.join("lytra-term").join("history.tsv"));
        if let Some(text) = file.as_ref().and_then(|path| std::fs::read_to_string(path).ok()) {
            history.extend_from_own(&text);
        }
        history.file = file;
        history
    }

    /// Remembers a command run now, and saves it.
    pub fn push(&mut self, line: &str) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if self.add(line, Some(now))
            && let Some(path) = &self.file
            && let Err(error) = append(path, now, line.trim())
        {
            log::warn!("could not save the history to {}: {error}", path.display());
        }
    }

    /// Returns whether it was added (blank lines and repeats are not).
    fn add(&mut self, line: &str, time: Option<u64>) -> bool {
        let line = line.trim();
        if line.is_empty() || line.contains(['\n', '\r']) {
            return false;
        }
        if let Some(last) = self.entries.last_mut()
            && last.command == line
        {
            last.time = time.or(last.time);
            return false;
        }
        if self.entries.len() == LIMIT {
            self.entries.remove(0);
        }
        self.entries.push(Entry { command: line.to_owned(), time });
        true
    }

    /// Distinct commands that contain `filter` (case ignored), oldest first;
    /// each appears where, and with the time, it was last used.
    pub fn matching(&self, filter: &str) -> Vec<Entry> {
        let filter = filter.trim().to_lowercase();
        let mut seen = std::collections::HashSet::new();
        let mut out: Vec<Entry> = self
            .entries
            .iter()
            .rev()
            .filter(|e| filter.is_empty() || e.command.to_lowercase().contains(&filter))
            .filter(|e| seen.insert(e.command.as_str()))
            .cloned()
            .collect();
        // The same command from PSReadLine (no time) and from Lytra Term: keep
        // the time, whichever is later in the list.
        if out.iter().any(|e| e.time.is_none()) {
            let mut latest = std::collections::HashMap::new();
            for e in &self.entries {
                if let Some(time) = e.time {
                    latest.insert(e.command.as_str(), time);
                }
            }
            for entry in out.iter_mut().filter(|e| e.time.is_none()) {
                entry.time = latest.get(entry.command.as_str()).copied();
            }
        }
        out.reverse();
        out
    }

    /// The latest command that starts with `prefix` and is longer: what the
    /// input box suggests in gray.
    pub fn suggest(&self, prefix: &str) -> Option<&str> {
        if prefix.trim().is_empty() {
            return None;
        }
        self.entries
            .iter()
            .rev()
            .map(|e| e.command.as_str())
            .find(|c| c.len() > prefix.len() && c.starts_with(prefix))
    }

    /// PSReadLine's format: one command per line; a line ending in a
    /// backtick goes on in the next one. The box holds one line, so
    /// multi-line commands are skipped.
    fn extend_from_psreadline(&mut self, text: &str) {
        let mut continued = false;
        for line in text.lines() {
            let ends_continued = line.ends_with('`');
            if !continued && !ends_continued {
                self.add(line, None);
            }
            continued = ends_continued;
        }
    }

    /// Bash's format: one command per line; with HISTTIMEFORMAT set, after a
    /// line with its time, `#1766016000`.
    fn extend_from_bash(&mut self, text: &str) {
        let mut time = None;
        for line in text.lines() {
            match line.strip_prefix('#').and_then(|rest| rest.parse().ok()) {
                Some(secs) => time = Some(secs),
                None => {
                    self.add(line, time.take());
                }
            }
        }
    }

    /// Zsh's format: one command per line, with EXTENDED_HISTORY as
    /// `: 1766016000:0;ls` (time and duration). A line ending in a backslash
    /// goes on in the next one; such commands are skipped.
    fn extend_from_zsh(&mut self, bytes: &[u8]) {
        let mut continued = false;
        for line in unmetafy(bytes).lines() {
            let ends_continued = line.ends_with('\\');
            if !continued && !ends_continued {
                let timed = line.strip_prefix(": ").and_then(|rest| {
                    let (times, command) = rest.split_once(';')?;
                    let (time, _duration) = times.split_once(':')?;
                    Some((time.trim().parse().ok()?, command))
                });
                match timed {
                    Some((time, command)) => self.add(command, Some(time)),
                    None => self.add(line, None),
                };
            }
            continued = ends_continued;
        }
    }

    fn extend_from_own(&mut self, text: &str) {
        for line in text.lines() {
            if let Some((time, command)) = line.split_once('\t') {
                self.add(command, time.parse().ok());
            }
        }
    }
}

/// Zsh writes some bytes, among them many of the ones in accents and emoji,
/// as 0x83 and the byte with bit 5 flipped.
fn unmetafy(bytes: &[u8]) -> String {
    let mut bytes = bytes.iter();
    let mut out = Vec::with_capacity(bytes.len());
    while let Some(&byte) = bytes.next() {
        match byte {
            0x83 => out.extend(bytes.next().map(|next| next ^ 32)),
            _ => out.push(byte),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn append(path: &std::path::Path, time: u64, command: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{time}\t{command}")
}

fn psreadline_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?).join("Microsoft").join("Windows")
    } else {
        dirs::data_dir()?
    };
    Some(base.join("PowerShell").join("PSReadLine").join("ConsoleHost_history.txt"))
}

/// "3 min ago", "13 hours ago": how long before `now` a command ran.
pub fn ago(time: u64, now: u64) -> String {
    let secs = now.saturating_sub(time);
    let (n, unit) = match secs {
        0..60 => return "just now".to_owned(),
        60..3600 => (secs / 60, "min"),
        3600..86_400 => (secs / 3600, "hour"),
        86_400..2_592_000 => (secs / 86_400, "day"),
        2_592_000..31_536_000 => (secs / 2_592_000, "month"),
        _ => (secs / 31_536_000, "year"),
    };
    let plural = if n == 1 || unit == "min" { "" } else { "s" };
    format!("{n} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(lines: &[&str]) -> History {
        let mut h = History::default();
        for line in lines {
            h.add(line, None);
        }
        h
    }

    fn commands(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.command.as_str()).collect()
    }

    #[test]
    fn matching_is_distinct_and_keeps_the_last_use() {
        let h = history(&["ls", "cargo run", "ls", "Cargo test", "  "]);
        assert_eq!(commands(&h.matching("")), ["cargo run", "ls", "Cargo test"]);
        assert_eq!(commands(&h.matching("CARGO")), ["cargo run", "Cargo test"]);
    }

    #[test]
    fn suggests_the_latest_longer_match() {
        let h = history(&["cargo test", "cargo run", "git status"]);
        assert_eq!(h.suggest("cargo "), Some("cargo run"));
        assert_eq!(h.suggest("cargo run"), None, "nothing to add");
        assert_eq!(h.suggest(""), None);
    }

    #[test]
    fn reads_bash_files_with_and_without_times() {
        let mut h = History::default();
        h.extend_from_bash("ls\n#1766016000\ngit status\n# a note\n");
        let entries: Vec<_> = h.entries.iter().map(|e| (e.command.as_str(), e.time)).collect();
        assert_eq!(
            entries,
            [("ls", None), ("git status", Some(1_766_016_000)), ("# a note", None)]
        );
    }

    #[test]
    fn reads_zsh_files() {
        let mut h = History::default();
        let text = b": 1766016000:0;git status\nls\nfor f in *; do\\\necho\\\ndone\necho \xc3\x83\xb1; pwd\n";
        h.extend_from_zsh(text);
        let entries: Vec<_> = h.entries.iter().map(|e| (e.command.as_str(), e.time)).collect();
        // Zsh writes the second byte of "\u{d1}" (c3 91) as 83 b1.
        assert_eq!(
            entries,
            [("git status", Some(1_766_016_000)), ("ls", None), ("echo \u{d1}; pwd", None)]
        );
    }

    #[test]
    fn reads_psreadline_files() {
        let mut h = History::default();
        h.extend_from_psreadline("ls\nGet-Thing `\n  -Name x\ncd ..\ncd ..\n");
        assert_eq!(commands(&h.matching("")), ["ls", "cd .."]);
    }

    #[test]
    fn times_come_from_our_own_file() {
        let mut h = History::default();
        h.extend_from_psreadline("ls\ncargo run\n");
        h.extend_from_own("100\tcargo run\nbad line\n200\tgit status\n");
        let m = h.matching("");
        assert_eq!(commands(&m), ["ls", "cargo run", "git status"]);
        assert_eq!(m.iter().map(|e| e.time).collect::<Vec<_>>(), [None, Some(100), Some(200)]);
    }

    #[test]
    fn time_ago_reads_like_warp() {
        assert_eq!(ago(1000, 1030), "just now");
        assert_eq!(ago(0, 180), "3 min ago");
        assert_eq!(ago(0, 3600), "1 hour ago");
        assert_eq!(ago(0, 13 * 3600 + 5), "13 hours ago");
        assert_eq!(ago(0, 2 * 86_400), "2 days ago");
        assert_eq!(ago(500, 100), "just now", "clock went back");
    }
}

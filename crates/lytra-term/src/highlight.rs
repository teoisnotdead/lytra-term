//! Warp-style coloring of the command line in the input box:
//!
//! - the program, when it exists on the system (`cargo`, `claude`): green;
//! - its subcommand, a plain word right after it (`run`, `update`): blue;
//! - everything else (flags, paths, values): normal.
//!
//! Shell commands that are not files count as programs too: PowerShell
//! aliases (`cd`, `ls`) and cmdlets (`Get-ChildItem`), and what Bash has
//! built in (`export`).

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use lytra_term_terminal::Syntax;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Command,
    Subcommand,
    Plain,
}

/// Splits `line` into colored byte ranges that cover all of it.
pub fn spans(line: &str, is_program: impl FnOnce(&str) -> bool) -> Vec<(Range<usize>, Kind)> {
    let words = words(line);
    let command_found = words.first().is_some_and(|w| is_program(&line[w.clone()]));
    let mut out = Vec::new();
    let mut at = 0;
    for (i, word) in words.into_iter().enumerate() {
        let kind = match i {
            0 if command_found => Kind::Command,
            1 if command_found && is_subcommand(&line[word.clone()]) => Kind::Subcommand,
            _ => Kind::Plain,
        };
        if kind != Kind::Plain {
            if at < word.start {
                out.push((at..word.start, Kind::Plain));
            }
            at = word.end;
            out.push((word, kind));
        }
    }
    if at < line.len() {
        out.push((at..line.len(), Kind::Plain));
    }
    out
}

/// Byte ranges of the space-separated words.
fn words(line: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, ch) in line.char_indices() {
        match (ch.is_whitespace(), start) {
            (true, Some(s)) => {
                words.push(s..i);
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        words.push(s..line.len());
    }
    words
}

/// A plain word like `run` or `update`, not a flag, path or value.
fn is_subcommand(word: &str) -> bool {
    word.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':')
}

/// Answers "can the shell run this?", remembering the answers so typing
/// does not search the disk on every key.
#[derive(Debug, Default)]
pub struct Programs {
    syntax: Syntax,
    known: HashMap<String, bool>,
    /// Every command name, listed the first time completion needs it.
    names: Option<Vec<String>>,
}

impl Programs {
    pub fn new(syntax: Syntax) -> Self {
        Self { syntax, ..Self::default() }
    }

    /// Commands to offer when completing the first word: programs in the
    /// PATH, shell aliases and common cmdlets.
    pub fn names(&mut self) -> &[String] {
        self.names.get_or_insert_with(|| {
            let mut names = list_programs();
            let (own, more) = match self.syntax {
                Syntax::PowerShell => (SHELL_ALIASES, COMMON_CMDLETS),
                Syntax::Posix => (BASH_BUILTINS, UNIX_TOOLS),
            };
            names.extend(own.iter().chain(more).map(|s| (*s).to_owned()));
            names
        })
    }

    pub fn exists(&mut self, name: &str) -> bool {
        // Paths and odd names are not looked up.
        if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            return false;
        }
        let key = name.to_ascii_lowercase();
        let built_in = match self.syntax {
            Syntax::PowerShell => is_shell_command(&key),
            Syntax::Posix => [BASH_BUILTINS, UNIX_TOOLS].iter().any(|l| l.contains(&name)),
        };
        if built_in {
            return true;
        }
        if let Some(&found) = self.known.get(&key) {
            return found;
        }
        let found = find_program(&key);
        self.known.insert(key, found);
        found
    }
}

/// Built-in PowerShell aliases (the ones every session has).
const SHELL_ALIASES: &[&str] = &[
    "cat", "cd", "chdir", "clear", "cls", "copy", "cp", "del", "diff", "dir", "echo", "erase",
    "exit", "foreach", "gc", "gci", "gcm", "gi", "gl", "gm", "gps", "gs", "h", "history", "iex",
    "ii", "irm", "iwr", "kill", "ls", "man", "md", "mkdir", "mount", "move", "mv", "ni", "popd",
    "ps", "pushd", "pwd", "r", "rd", "ren", "rm", "rmdir", "select", "set", "si", "sl", "sleep",
    "sort", "start", "tee", "type", "where", "write",
];

/// What Bash and Zsh run by themselves.
const BASH_BUILTINS: &[&str] = &[
    "alias", "bg", "cd", "command", "declare", "echo", "eval", "exec", "exit", "export", "fg",
    "history", "jobs", "kill", "local", "popd", "printf", "pushd", "pwd", "read", "set", "shopt",
    "source", "test", "time", "trap", "type", "ulimit", "umask", "unalias", "unset", "wait",
];

/// Tools every Unix has. Git Bash has them too, in a folder that is only in
/// its own PATH.
const UNIX_TOOLS: &[&str] = &[
    "awk", "basename", "cat", "chmod", "clear", "cp", "curl", "cut", "date", "diff", "dirname",
    "du", "env", "find", "grep", "gzip", "head", "less", "ln", "ls", "mkdir", "mv", "ps", "rm",
    "rmdir", "sed", "sleep", "sort", "ssh", "tail", "tar", "tee", "touch", "tr", "uniq", "wc",
    "which", "xargs",
];

/// Cmdlets offered by completion (any `Verb-Noun` is colored as one).
const COMMON_CMDLETS: &[&str] = &[
    "Copy-Item",
    "Get-ChildItem",
    "Get-Command",
    "Get-Content",
    "Get-Help",
    "Get-Location",
    "Get-Process",
    "Invoke-RestMethod",
    "Invoke-WebRequest",
    "Move-Item",
    "New-Item",
    "Remove-Item",
    "Rename-Item",
    "Select-String",
    "Set-Content",
    "Set-Location",
    "Start-Process",
    "Stop-Process",
    "Test-Path",
];

/// Verbs of PowerShell cmdlets (`Get-ChildItem`, `Set-Location`...).
const CMDLET_VERBS: &[&str] = &[
    "add",
    "clear",
    "compare",
    "convertfrom",
    "convertto",
    "copy",
    "disable",
    "enable",
    "enter",
    "exit",
    "export",
    "find",
    "foreach",
    "format",
    "get",
    "import",
    "install",
    "invoke",
    "join",
    "measure",
    "move",
    "new",
    "out",
    "pop",
    "push",
    "read",
    "remove",
    "rename",
    "resolve",
    "restart",
    "select",
    "set",
    "sort",
    "split",
    "start",
    "stop",
    "test",
    "uninstall",
    "update",
    "wait",
    "where",
    "write",
];

/// `name` is lowercase.
fn is_shell_command(name: &str) -> bool {
    if SHELL_ALIASES.contains(&name) {
        return true;
    }
    name.split_once('-').is_some_and(|(verb, noun)| {
        CMDLET_VERBS.contains(&verb) && !noun.is_empty() && noun.chars().all(char::is_alphanumeric)
    })
}

/// Executable extensions: on Windows "cargo" means "cargo.exe" (or .cmd,
/// .bat...), see PATHEXT; elsewhere none.
fn path_extensions() -> Vec<String> {
    if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_ascii_lowercase)
            .collect()
    } else {
        vec![String::new()]
    }
}

fn find_program(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    let extensions = path_extensions();
    let has_extension = extensions.iter().any(|e| !e.is_empty() && name.ends_with(e.as_str()));
    std::env::split_paths(&path).any(|dir| {
        let candidates: Vec<PathBuf> = if has_extension {
            vec![dir.join(name)]
        } else {
            extensions.iter().map(|ext| dir.join(format!("{name}{ext}"))).collect()
        };
        candidates.iter().any(|candidate| candidate.is_file())
    })
}

/// Names of the programs in the PATH folders, without their extension.
fn list_programs() -> Vec<String> {
    let Some(path) = std::env::var_os("PATH") else { return Vec::new() };
    let extensions = path_extensions();
    let mut names = Vec::new();
    for dir in std::env::split_paths(&path) {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let lower = name.to_ascii_lowercase();
            let stem = extensions
                .iter()
                .find(|ext| lower.ends_with(ext.as_str()))
                .map(|ext| &name[..name.len() - ext.len()]);
            if let Some(stem) = stem.filter(|s| !s.is_empty())
                && entry.file_type().is_ok_and(|t| !t.is_dir())
            {
                names.push(stem.to_owned());
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colored(line: &str, programs: &[&str]) -> Vec<(String, Kind)> {
        spans(line, |w| programs.contains(&w))
            .into_iter()
            .map(|(range, kind)| (line[range].to_owned(), kind))
            .collect()
    }

    #[test]
    fn program_and_subcommand_like_warp() {
        assert_eq!(
            colored("cargo run --release", &["cargo"]),
            [
                ("cargo".to_owned(), Kind::Command),
                (" ".to_owned(), Kind::Plain),
                ("run".to_owned(), Kind::Subcommand),
                (" --release".to_owned(), Kind::Plain),
            ]
        );
    }

    #[test]
    fn unknown_commands_and_paths_stay_plain() {
        assert_eq!(
            colored(r"cd lytra-term\", &["cargo"]),
            [(r"cd lytra-term\".to_owned(), Kind::Plain)]
        );
        assert_eq!(
            colored(r"git C:\x", &["git"]),
            [("git".to_owned(), Kind::Command), (r" C:\x".to_owned(), Kind::Plain)]
        );
    }

    #[test]
    fn spans_cover_the_whole_line() {
        let line = "  claude   update  ";
        let joined: String =
            spans(line, |w| w == "claude").into_iter().map(|(r, _)| &line[r]).collect();
        assert_eq!(joined, line);
    }

    #[test]
    fn each_shell_has_its_own_commands() {
        let mut bash = Programs::new(Syntax::Posix);
        assert!(bash.exists("export") && bash.exists("grep"));
        assert!(!bash.exists("Get-ChildItem"));
        assert!(!bash.names().contains(&"Get-ChildItem".to_owned()));
        assert!(!Programs::default().exists("shopt"));
    }

    #[test]
    fn powershell_commands_count_as_programs() {
        let mut programs = Programs::default();
        assert!(programs.exists("cd"));
        assert!(programs.exists("Get-ChildItem"));
        assert!(!programs.exists("lytra-term-render"), "a hyphen alone is not a cmdlet");
    }

    #[test]
    fn finds_real_programs() {
        let mut programs = Programs::default();
        assert!(programs.exists("cargo"), "cargo runs these tests, so it is on the PATH");
        assert!(!programs.exists("surely-not-a-program-xyz"));
        assert!(!programs.exists(r"C:\cargo"));
    }

    #[test]
    fn lists_command_names() {
        let mut programs = Programs::default();
        let names = programs.names();
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("cargo")), "found in the PATH");
        assert!(names.iter().any(|n| n == "Set-Location"));
        assert!(!names.iter().any(|n| n.to_ascii_lowercase().ends_with(".exe")));
    }
}

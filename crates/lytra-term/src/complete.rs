//! Tab completion in the input box: program names for the first word of a
//! command, files and folders for the rest. Pure apart from reading the
//! folder being completed.

use std::borrow::Cow;
use std::ops::Range;
use std::path::{Path, PathBuf};

use lytra_term_terminal::Syntax;

/// Most candidates listed for one completion.
const MAX_ITEMS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// What replaces the word, quoted if needed (`'My Documents\'`).
    pub replacement: String,
    /// What the menu shows (`My Documents\`).
    pub label: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// Byte range of the word being completed: from its start to the cursor.
    pub range: Range<usize>,
    pub items: Vec<Candidate>,
}

impl Completion {
    /// The longest start all replacements share.
    pub fn common_prefix(&self) -> &str {
        let Some(first) = self.items.first() else { return "" };
        let mut end = first.replacement.len();
        for item in &self.items[1..] {
            end = first
                .replacement
                .char_indices()
                .zip(item.replacement.chars())
                .find(|((_, a), b)| a != b)
                .map_or(end.min(item.replacement.len()), |((i, _), _)| i)
                .min(end);
        }
        &first.replacement[..end]
    }
}

/// Completes the word that ends at `cursor` in `line`. `cwd` is the shell's
/// folder; `commands` are the program names to offer for a first word.
pub fn complete(
    line: &str,
    cursor: usize,
    cwd: Option<&Path>,
    commands: &[String],
    syntax: Syntax,
) -> Option<Completion> {
    let before = &line[..cursor];
    let start = word_start(before, syntax);
    let word = unquote(&before[start..], syntax);
    let word = word.as_ref();
    let is_command = before[..start]
        .trim_end()
        .chars()
        .next_back()
        .is_none_or(|c| matches!(c, '|' | ';' | '&' | '('));
    let path_like = word.contains(['/', '\\']) || word.starts_with(['.', '~']);

    let mut items = if is_command && !path_like {
        if word.is_empty() {
            return None;
        }
        command_candidates(word, commands)
    } else {
        path_candidates(word, cwd, syntax)
    };
    if items.is_empty() {
        return None;
    }
    items.truncate(MAX_ITEMS);
    Some(Completion { range: start..cursor, items })
}

fn command_candidates(word: &str, commands: &[String]) -> Vec<Candidate> {
    let word = word.to_lowercase();
    let mut names: Vec<&String> =
        commands.iter().filter(|c| c.to_lowercase().starts_with(&word)).collect();
    names.sort_by_key(|c| c.to_lowercase());
    names.dedup_by_key(|c| c.to_lowercase());
    names
        .into_iter()
        .map(|name| Candidate { replacement: name.clone(), label: name.clone(), is_dir: false })
        .collect()
}

fn path_candidates(word: &str, cwd: Option<&Path>, syntax: Syntax) -> Vec<Candidate> {
    let split = word.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (dir_part, prefix) = word.split_at(split);
    let Some(dir) = resolve_dir(dir_part, cwd) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };

    let separator = match dir_part.chars().next_back() {
        Some(sep @ ('/' | '\\')) => sep,
        _ if syntax == Syntax::Posix => '/',
        _ => std::path::MAIN_SEPARATOR,
    };
    let lower_prefix = prefix.to_lowercase();
    let mut items: Vec<Candidate> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let matches = if cfg!(windows) {
                name.to_lowercase().starts_with(&lower_prefix)
            } else {
                name.starts_with(prefix)
            };
            // Hidden files only when asked for with a leading dot.
            if !matches || (name.starts_with('.') && !prefix.starts_with('.')) {
                return None;
            }
            let is_dir = entry.path().is_dir();
            let label = if is_dir { format!("{name}{separator}") } else { name };
            let replacement = quote(&format!("{dir_part}{label}"), syntax);
            Some(Candidate { replacement, label, is_dir })
        })
        .collect();
    items.sort_by_key(|c| c.label.to_lowercase());
    items
}

/// The folder `dir_part` (as typed, ending in a separator or empty) names.
fn resolve_dir(dir_part: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    if dir_part.is_empty() {
        return cwd.map(Path::to_path_buf);
    }
    let expanded = expand_home(dir_part)?;
    if expanded.is_absolute() || dir_part.starts_with(['/', '\\']) {
        return Some(expanded);
    }
    cwd.map(|cwd| cwd.join(expanded))
}

/// Replaces a leading `~` with the home folder: `~\Desktop` is how the
/// prompt header shows a folder.
pub fn expand_home(path: &str) -> Option<PathBuf> {
    let Some(rest) = path.strip_prefix('~') else { return Some(PathBuf::from(path)) };
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = PathBuf::from(std::env::var_os(var)?);
    let rest = rest.trim_start_matches(['/', '\\']);
    Some(if rest.is_empty() { home } else { home.join(rest) })
}

/// Where the word that ends `before` starts: after the last space that is
/// not inside quotes.
fn word_start(before: &str, syntax: Syntax) -> usize {
    let mut quote = None;
    let mut start = 0;
    let mut escaped = false;
    for (i, ch) in before.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        if syntax == Syntax::Posix && ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        match (ch, quote) {
            ('\'' | '"', None) => quote = Some(ch),
            (c, Some(q)) if c == q => quote = None,
            (c, None) if c.is_whitespace() => start = i + c.len_utf8(),
            _ => {}
        }
    }
    start
}

/// A word without the quotes the shell would remove.
fn unquote(word: &str, syntax: Syntax) -> Cow<'_, str> {
    if syntax == Syntax::PowerShell {
        let word = word.strip_prefix(['\'', '"']).unwrap_or(word);
        return word.strip_suffix(['\'', '"']).unwrap_or(word).into();
    }
    // Quotes may start anywhere: ~/'My Docs'/notes.
    let mut out = String::with_capacity(word.len());
    let mut quote = None;
    let mut chars = word.chars();
    while let Some(ch) = chars.next() {
        match (ch, quote) {
            ('\'' | '"', None) => quote = Some(ch),
            (c, Some(q)) if c == q => quote = None,
            ('\\', None | Some('"')) => out.extend(chars.next()),
            _ => out.push(ch),
        }
    }
    out.into()
}

/// Single-quotes a path the shell would otherwise split or interpret.
pub fn quote(path: &str, syntax: Syntax) -> String {
    if syntax == Syntax::Posix {
        return quote_posix(path);
    }
    if path.contains([' ', '\'', '"', '$', '&', '(', ')', ';', '`', '{', '}', '@', ',']) {
        format!("'{}'", path.replace('\'', "''"))
    } else {
        path.to_owned()
    }
}

fn quote_posix(path: &str) -> String {
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.to_owned() };
    // In quotes "~" would not be the home folder.
    let (home, rest) = match path.strip_prefix("~/") {
        Some(rest) => ("~/", rest),
        None => ("", path.as_str()),
    };
    let plain = |c: char| c.is_alphanumeric() || "/._-+:@%,=".contains(c);
    if rest.chars().all(plain) || path == "~" {
        path
    } else {
        format!("{home}'{}'", rest.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder with `files` (a trailing `/` makes a folder).
    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lytra-term-complete-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for file in files {
            match file.strip_suffix('/') {
                Some(sub) => std::fs::create_dir_all(dir.join(sub)).expect("create test folder"),
                None => {
                    std::fs::create_dir_all(&dir).expect("create test folder");
                    std::fs::write(dir.join(file), "").expect("create test file");
                }
            }
        }
        dir
    }

    fn labels(c: &Completion) -> Vec<&str> {
        c.items.iter().map(|i| i.label.as_str()).collect()
    }

    const SEP: char = std::path::MAIN_SEPARATOR;
    const PS: Syntax = Syntax::PowerShell;

    #[test]
    fn bash_paths_have_their_own_quotes_and_separator() {
        let quote = |path: &str| quote(path, Syntax::Posix);
        assert_eq!(quote("src/main.rs"), "src/main.rs");
        assert_eq!(quote("My Docs/it's"), r"'My Docs/it'\''s'");
        assert_eq!(quote("~/My Docs/"), "~/'My Docs/'");
        assert_eq!(quote("a$b"), "'a$b'");

        let dir = folder("bash", &["My Docs/", "My Docs/notes.txt", "src/"]);
        let first = |line: &str| {
            let c = complete(line, line.len(), Some(&dir), &[], Syntax::Posix).expect("completes");
            (c.range.start, c.items[0].replacement.clone())
        };
        assert_eq!(first("cd sr"), (3, "src/".to_owned()));
        assert_eq!(first("cd My"), (3, "'My Docs/'".to_owned()));
        let notes = (4, "'My Docs/notes.txt'".to_owned());
        assert_eq!(first("cat 'My Docs/n"), notes);
        assert_eq!(first("cat 'My Docs/'n"), notes);
        assert_eq!(first(r"cat My\ Docs/n"), notes);
    }

    #[test]
    fn completes_files_and_folders_in_the_shell_folder() {
        let dir = folder("files", &["src/", "Cargo.toml", "Cargo.lock", ".git/", "README.md"]);
        let c = complete("cat Car", 7, Some(&dir), &[], PS).expect("completes");
        assert_eq!(c.range, 4..7);
        assert_eq!(labels(&c), ["Cargo.lock", "Cargo.toml"]);
        assert_eq!(c.common_prefix(), "Cargo.");

        let c = complete("cd ", 3, Some(&dir), &[], PS).expect("completes");
        assert_eq!(labels(&c), ["Cargo.lock", "Cargo.toml", "README.md", &format!("src{SEP}")]);
        assert!(c.items[3].is_dir);
        let c = complete("cd .g", 5, Some(&dir), &[], PS).expect("completes");
        assert_eq!(labels(&c), [format!(".git{SEP}")], "hidden only with a dot");
    }

    #[test]
    fn completes_inside_subfolders_and_quotes_spaces() {
        let dir = folder("sub", &["My Docs/", "My Docs/notes.txt"]);
        let c = complete("ls My", 5, Some(&dir), &[], PS).expect("completes");
        assert_eq!(c.items[0].replacement, format!("'My Docs{SEP}'"));
        let line = "ls 'My Docs/n";
        let c = complete(line, line.len(), Some(&dir), &[], PS).expect("completes");
        assert_eq!(c.range, 3..line.len());
        assert_eq!(c.items[0].replacement, "'My Docs/notes.txt'");
    }

    #[test]
    fn first_word_completes_commands() {
        let commands: Vec<String> =
            ["cargo", "Cargo", "cat", "git"].iter().map(|s| s.to_string()).collect();
        let c = complete("ca", 2, None, &commands, PS).expect("completes");
        assert_eq!(labels(&c), ["cargo", "cat"]);
        assert_eq!(c.common_prefix(), "ca");
        let c = complete("ls | gi", 7, None, &commands, PS).expect("completes");
        assert_eq!(labels(&c), ["git"], "after a pipe comes a command");
        assert_eq!(complete("", 0, None, &commands, PS), None);
    }

    #[test]
    fn home_is_expanded() {
        let home = expand_home("~").expect("home");
        assert!(home.is_absolute());
        assert_eq!(expand_home(r"~\Desktop").expect("home"), home.join("Desktop"));
        assert_eq!(expand_home("C:/x").expect("home"), PathBuf::from("C:/x"));
    }
}

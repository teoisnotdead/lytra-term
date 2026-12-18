//! Looks for a text in the files of a folder, like ripgrep: skipping what
//! `.gitignore` leaves out and files that are not text. Runs on a thread of
//! its own and reports what it finds in batches.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ignore::WalkBuilder;
use regex::{Regex, RegexBuilder};

/// The search stops after this many lines: nobody reads more.
pub const MAX_LINES: usize = 2000;
/// Bigger files are data, not something to read.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// How often results are reported while searching.
const REPORT_EVERY: Duration = Duration::from_millis(100);
/// Characters of a line kept before the match, so it shows in a narrow list.
const CONTEXT_BEFORE: usize = 12;
/// Characters of a line kept from there.
const SNIPPET: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    pub path: PathBuf,
    pub lines: Vec<FoundLine>,
}

/// A line with the text; of several matches in it, the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundLine {
    /// From 0.
    pub line: usize,
    /// Bytes of the match in the line.
    pub range: Range<usize>,
    /// The part of the line around the match, and the match in it.
    pub snippet: String,
    pub mark: Range<usize>,
}

/// What a search reports: more files, and whether it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    /// Which search this is from.
    pub id: u64,
    pub files: Vec<FoundFile>,
    pub done: bool,
}

/// How the text is looked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// Capital letters count.
    pub case: bool,
    /// The text is a regular expression.
    pub regex: bool,
}

/// What to look for in each line; `None` when it is not a valid regular
/// expression.
pub fn pattern(query: &str, options: Options) -> Option<Regex> {
    let escaped = if options.regex { query.to_owned() } else { regex::escape(query) };
    RegexBuilder::new(&escaped).case_insensitive(!options.case).build().ok()
}

/// Searches `root`, calling `report` with each batch, until the end,
/// [`MAX_LINES`] or `cancelled`.
pub fn search(
    id: u64,
    root: &Path,
    pattern: &Regex,
    cancelled: impl Fn() -> bool,
    mut report: impl FnMut(Batch),
) {
    // Hidden files count (.github, .gitignore) but not git's own folder.
    let walk = WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .sort_by_file_name(|a, b| a.cmp(b))
        .build();

    let mut files = Vec::new();
    let mut total = 0;
    let mut last_report = Instant::now();
    for entry in walk.flatten() {
        if cancelled() {
            return;
        }
        if entry.file_type().is_some_and(|kind| kind.is_file())
            && entry.metadata().is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES)
            && let Some(text) = read_text(entry.path())
        {
            let lines = lines_with(&text, pattern, MAX_LINES - total);
            if !lines.is_empty() {
                total += lines.len();
                files.push(FoundFile { path: entry.into_path(), lines });
            }
        }
        if total >= MAX_LINES {
            break;
        }
        if !files.is_empty() && last_report.elapsed() >= REPORT_EVERY {
            report(Batch { id, files: std::mem::take(&mut files), done: false });
            last_report = Instant::now();
        }
    }
    report(Batch { id, files, done: true });
}

/// The text of a file, or `None` when it is not text.
fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    // The editor does not count the mark some editors start files with.
    Some(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))
}

fn lines_with(text: &str, pattern: &Regex, max: usize) -> Vec<FoundLine> {
    text.lines()
        .enumerate()
        .filter_map(|(line, text)| {
            // "x*" also matches nothing at all: that is not a result.
            let range = pattern.find_iter(text).map(|m| m.range()).find(|r| !r.is_empty())?;
            let (snippet, mark) = snippet(text, &range);
            Some(FoundLine { line, range, snippet, mark })
        })
        .take(max)
        .collect()
}

/// The line from a little before the match, without its indentation.
fn snippet(line: &str, found: &Range<usize>) -> (String, Range<usize>) {
    let indent = line.len() - line.trim_start().len();
    let indent = indent.min(found.start);
    let before = &line[indent..found.start];
    let cut = before.char_indices().rev().nth(CONTEXT_BEFORE).map(|(at, ch)| at + ch.len_utf8());
    let (lead, start) = match cut {
        Some(at) => ("…", indent + at),
        None => ("", indent),
    };
    let visible = |ch: char| if ch.is_control() { ' ' } else { ch };
    let mut text = lead.to_owned();
    text.extend(line[start..found.start].chars().map(visible));
    let mark_start = text.len();
    text.extend(line[found.clone()].chars().map(visible));
    let mark = mark_start..text.len();
    text.extend(line[found.end..].chars().take(SNIPPET).map(visible));
    (text.trim_end().to_owned(), mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lytra-term-find-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (file, content) in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
            std::fs::write(path, content).expect("file");
        }
        dir
    }

    fn plain(query: &str) -> Regex {
        pattern(query, Options::default()).expect("pattern")
    }

    fn found(root: &Path, query: &str) -> Vec<(String, Vec<usize>)> {
        let mut all = Vec::new();
        let mut done = false;
        search(
            7,
            root,
            &plain(query),
            || false,
            |batch| {
                assert_eq!(batch.id, 7);
                all.extend(batch.files);
                done |= batch.done;
            },
        );
        assert!(done);
        all.into_iter()
            .map(|file| {
                let name = file.path.strip_prefix(root).expect("inside").display().to_string();
                (name.replace('\\', "/"), file.lines.iter().map(|l| l.line).collect())
            })
            .collect()
    }

    #[test]
    fn skips_ignored_and_binary_files() {
        let root = temp_folder(
            "skip",
            &[
                (".gitignore", b"target\n"),
                (".git/config", b"hola"),
                ("target/out.txt", b"hola"),
                ("image.bin", b"hola\0hola"),
                (".github/ci.yml", b"run: hola"),
                ("src/main.rs", b"// nada\r\nfn HOLA() {}\r\nhola hola\r\n"),
            ],
        );
        assert_eq!(
            found(&root, "hola"),
            [(".github/ci.yml".to_owned(), vec![0]), ("src/main.rs".to_owned(), vec![1, 2])]
        );
        assert!(found(&root, "no está").is_empty());
    }

    #[test]
    fn a_cancelled_search_reports_nothing() {
        let root = temp_folder("cancel", &[("a.txt", b"hola")]);
        search(1, &root, &plain("hola"), || true, |_| panic!("cancelled"));
    }

    #[test]
    fn options_change_what_matches() {
        let lines = |query: &str, case: bool, regex: bool| -> Option<Vec<usize>> {
            let pattern = pattern(query, Options { case, regex })?;
            let text = "CANCIÓN\ncanción a.b\nnúmero 42 axb";
            Some(lines_with(text, &pattern, 10).iter().map(|found| found.line).collect())
        };
        assert_eq!(lines("canción", false, false), Some(vec![0, 1]));
        assert_eq!(lines("canción", true, false), Some(vec![1]));
        assert_eq!(lines("a.b", false, false), Some(vec![1]), "a point is a point");
        assert_eq!(lines("a.b", false, true), Some(vec![1, 2]));
        assert_eq!(lines(r"\d+", false, true), Some(vec![2]));
        assert_eq!(lines("z*", false, true), Some(vec![]), "matches of nothing");
        assert_eq!(lines("(", false, true), None);
        assert_eq!(lines("(", false, false), Some(vec![]));
    }

    #[test]
    fn snippets_start_near_the_match() {
        let (text, mark) = snippet("\t\tlet a = 1;", &(6..7));
        assert_eq!((text.as_str(), &text[mark]), ("let a = 1;", "a"));
        let long = "aaaa bbbb cccc dddd MATCH end";
        let (text, mark) = snippet(long, &(20..25));
        assert_eq!((text.as_str(), &text[mark]), ("…b cccc dddd MATCH end", "MATCH"));
    }
}

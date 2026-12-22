//! `sample-notes <folder> [--notes 5000] [--words 300] [--seed 1]`
//!
//! Writes made-up notes to a new folder. The same options always give the
//! same notes, so measurements can be compared.

mod notes;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::notes::{Note, Options};

fn main() -> anyhow::Result<()> {
    let (folder, options) = parse(std::env::args().skip(1))?;
    let notes = notes::generate(options);
    write(&folder, &notes)?;
    let bytes: usize = notes.iter().map(|note| note.text.len()).sum();
    println!("{} notes, {:.1} MB in {}", notes.len(), bytes as f64 / 1e6, folder.display());
    Ok(())
}

fn parse(args: impl IntoIterator<Item = String>) -> anyhow::Result<(PathBuf, Options)> {
    let mut folder = None;
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut number = || -> anyhow::Result<usize> {
            let value = args.next().with_context(|| format!("{arg} needs a number"))?;
            value.parse().with_context(|| format!("{arg}: {value} is not a number"))
        };
        match arg.as_str() {
            "--notes" => options.notes = number()?,
            "--words" => options.words = number()?,
            "--seed" => options.seed = number()? as u64,
            _ if arg.starts_with('-') => bail!("unknown option {arg}"),
            _ if folder.is_none() => folder = Some(PathBuf::from(arg)),
            _ => bail!("only one folder, please"),
        }
    }
    Ok((folder.context("where to? sample-notes <folder>")?, options))
}

/// Writes the notes to `folder`, which must be new or empty: this must never
/// mix with somebody's real notes.
fn write(folder: &Path, notes: &[Note]) -> anyhow::Result<()> {
    if folder.exists() {
        let mut entries =
            fs::read_dir(folder).with_context(|| format!("could not read {}", folder.display()))?;
        if entries.next().is_some() {
            bail!("{} is not empty: pick a new folder", folder.display());
        }
    }
    for note in notes {
        let path = folder.join(&note.path);
        let parent = path.parent().unwrap_or(folder);
        fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
        fs::write(&path, &note.text)
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> anyhow::Result<(PathBuf, Options)> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn options_have_defaults() {
        let (folder, options) = args("out").expect("valid");
        assert_eq!((folder, options), (PathBuf::from("out"), Options::default()));
        let (_, options) = args("out --notes 10 --words 20 --seed 3").expect("valid");
        assert_eq!(options, Options { notes: 10, words: 20, seed: 3 });
    }

    #[test]
    fn mistakes_are_told() {
        assert!(args("").is_err());
        assert!(args("out --notes many").is_err());
        assert!(args("out --what").is_err());
        assert!(args("one two").is_err());
    }

    #[test]
    fn a_folder_with_something_in_it_is_left_alone() {
        let folder = std::env::temp_dir().join(format!("sample-notes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let notes = notes::generate(Options { notes: 20, words: 10, seed: 1 });
        write(&folder, &notes).expect("a new folder");
        assert!(folder.join(&notes[0].path).is_file());
        assert!(write(&folder, &notes).is_err(), "it has notes now");
        fs::remove_dir_all(&folder).expect("clean up");
    }
}

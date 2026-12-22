//! The themes in a folder, one per file: `<name>.toml`. A file named like a
//! built-in theme replaces it.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::{BUILTIN_THEMES, FileError, Owner, Theme, ThemeError, ThemeFile, parse_toml};

/// Themes may start from other themes; deeper chains than this are taken
/// for a loop.
const MAX_THEME_DEPTH: usize = 8;

/// Name of the themes the user creates; from the second on, with a number.
const NEW_THEME: &str = "my-theme";

/// The file of the theme called `name` in the folder `dir`.
pub fn path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.toml"))
}

/// Writes the built-in themes to `dir` when it does not exist yet, so they
/// can be seen, changed and copied there.
pub fn create(dir: &Path, owner: Owner) -> std::io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    for name in BUILTIN_THEMES {
        if let Some(theme) = Theme::builtin(name) {
            std::fs::write(path(dir, name), theme.to_theme_file(name, owner))?;
        }
    }
    Ok(())
}

/// The themes to pick from, by name: the built-in ones and then the files in
/// `dir`. Files with mistakes are left out.
pub fn list(dir: &Path) -> Vec<(String, Theme)> {
    let mut own: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .filter(|name| !BUILTIN_THEMES.contains(&name.as_str()))
        .collect();
    own.sort();
    BUILTIN_THEMES
        .iter()
        .map(|name| (*name).to_owned())
        .chain(own)
        .filter_map(|name| match named(&name, Some(dir), 0) {
            Ok(theme) => Some((name, theme)),
            Err(err) => {
                log::warn!("theme {name}: {err}");
                None
            }
        })
        .collect()
}

/// Writes `theme` to a new file in `dir`, for the user to change, and
/// returns its name.
pub fn add(dir: &Path, theme: &Theme, owner: Owner) -> Result<String, FileError> {
    std::fs::create_dir_all(dir)
        .map_err(|source| FileError::Write { path: dir.to_owned(), source })?;
    let mut number = 1;
    loop {
        let name = match number {
            1 => NEW_THEME.to_owned(),
            n => format!("{NEW_THEME}-{n}"),
        };
        let file = path(dir, &name);
        // Never over a file that is there.
        let written = std::fs::File::create_new(&file)
            .and_then(|mut file| file.write_all(theme.to_theme_file(&name, owner).as_bytes()));
        match written {
            Ok(()) => return Ok(name),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(source) => return Err(FileError::Write { path: file, source }),
        }
    }
}

impl ThemeFile {
    /// The theme this describes: the one it starts from, looked up in `dir`
    /// and among the built-in ones, with its own colors on top.
    pub fn resolve(&self, dir: Option<&Path>) -> Result<Theme, ThemeError> {
        let base = match &self.preset {
            Some(name) => named(name, dir, 0)?,
            None => Theme::default(),
        };
        Ok(self.apply(base))
    }
}

/// The theme called `name`: the file `<name>.toml` in `themes`, else the
/// built-in theme of that name. `depth` counts the themes that led here.
fn named(name: &str, themes: Option<&Path>, depth: usize) -> Result<Theme, ThemeError> {
    let unknown = || ThemeError::Unknown { name: name.to_owned() };
    if depth > MAX_THEME_DEPTH {
        return Err(ThemeError::Loop { name: name.to_owned() });
    }
    // A name, not a path: themes come from their folder only.
    let plain = !name.is_empty() && !name.contains(['/', '\\', '.']);
    let Some(path) = themes.filter(|_| plain).map(|dir| path(dir, name)) else {
        return Theme::builtin(name).ok_or_else(unknown);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Theme::builtin(name).ok_or_else(unknown);
        }
        Err(source) => return Err(FileError::Read { path, source }.into()),
    };
    let file: ThemeFile = parse_toml(&text, &path)?;
    let base = match file.preset.as_deref() {
        // `dark.toml` starting from "dark" means the built-in one.
        Some(base) if base == name => Theme::builtin(name).ok_or_else(unknown)?,
        Some(base) => named(base, themes, depth + 1)?,
        None => Theme::default(),
    };
    Ok(file.apply(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Owner = Owner { app: "Lytra Test", window: "la prueba" };

    #[test]
    fn a_folder_of_themes_belongs_to_its_app() {
        let dir = std::env::temp_dir().join(format!("lytra-ui-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        create(&dir, OWNER).expect("create");
        let name = add(&dir, &Theme::default(), OWNER).expect("add");
        for name in BUILTIN_THEMES.into_iter().chain([name.as_str()]) {
            let text = std::fs::read_to_string(path(&dir, name)).expect("written");
            assert!(text.contains("de Lytra Test.") && text.contains("la prueba se"), "{text}");
        }
        assert_eq!(list(&dir).len(), BUILTIN_THEMES.len() + 1);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}

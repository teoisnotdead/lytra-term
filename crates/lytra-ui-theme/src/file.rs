//! Reading TOML files that people write by hand: what is wrong, and where.

use std::path::{Path, PathBuf};

/// Why a file could not be used.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("could not write {path}: {source}")]
    Write { path: PathBuf, source: std::io::Error },
    #[error("invalid config in {path}: {source}")]
    Parse {
        path: PathBuf,
        /// 1-based line of the mistake, when known.
        line: Option<usize>,
        source: Box<toml::de::Error>,
    },
}

impl FileError {
    /// One line for a notice in the window, such as
    /// `config.toml, line 3: unknown field `sise``.
    pub fn summary(&self) -> String {
        let file = |path: &Path| {
            path.file_name()
                .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
        };
        match self {
            Self::Read { path, source } | Self::Write { path, source } => {
                format!("{}: {source}", file(path))
            }
            Self::Parse { path, line, source } => {
                let message = source.message().lines().next().unwrap_or_default();
                match line {
                    Some(line) => format!("{}, line {line}: {message}", file(path)),
                    None => format!("{}: {message}", file(path)),
                }
            }
        }
    }
}

/// Reads `text`, the contents of the file at `path`.
pub fn parse_toml<T: serde::de::DeserializeOwned>(text: &str, path: &Path) -> Result<T, FileError> {
    toml::from_str(text).map_err(|source| {
        let line = source.span().map(|span| line_of(text, span.start));
        FileError::Parse { path: path.to_owned(), line, source: Box::new(source) }
    })
}

/// The line, from 1, that byte `at` of `text` is in.
pub fn line_of(text: &str, at: usize) -> usize {
    text.get(..at).unwrap_or(text).matches('\n').count() + 1
}

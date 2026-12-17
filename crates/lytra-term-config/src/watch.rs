//! Noticing changes to the config and theme files.
//!
//! A background thread looks at the files' modification time and size once a
//! second: a few `stat` calls, cheaper than a file-system watcher dependency
//! and the same on every platform.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::Config;

const INTERVAL: Duration = Duration::from_secs(1);

/// What is known about the files at one moment: name, modification time
/// and size of each one that exists.
type Fingerprint = Vec<(PathBuf, Option<SystemTime>, u64)>;

/// Calls `on_change` (from a background thread) whenever the config at
/// `path` or a file in its themes folder is saved, created or deleted.
pub fn watch(path: PathBuf, on_change: impl Fn() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("config-watch".into()).spawn(move || {
        let mut last = fingerprint(&path);
        loop {
            std::thread::sleep(INTERVAL);
            let now = fingerprint(&path);
            if now != last {
                last = now;
                on_change();
            }
        }
    });
    if let Err(err) = spawned {
        log::warn!("settings will not reload by themselves: {err}");
    }
}

fn fingerprint(config: &Path) -> Fingerprint {
    let mut files = vec![config.to_owned()];
    if let Ok(entries) = std::fs::read_dir(Config::themes_dir(config)) {
        files.extend(
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "toml")),
        );
    }
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            Some((path, meta.modified().ok(), meta.len()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_changes_with_the_files() {
        let dir = std::env::temp_dir().join(format!("lytra-term-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("themes")).expect("temp dir");
        let config = dir.join("config.toml");

        let empty = fingerprint(&config);
        assert!(empty.is_empty(), "nothing there yet");
        std::fs::write(&config, "[font]\n").expect("write");
        let one = fingerprint(&config);
        assert_eq!(one.len(), 1);
        std::fs::write(dir.join("themes").join("mine.toml"), "").expect("write");
        std::fs::write(dir.join("themes").join("notes.txt"), "").expect("write");
        let two = fingerprint(&config);
        assert_eq!(two.len(), 2, "only .toml files count");
        std::fs::write(&config, "[font]\nsize = 12\n").expect("write");
        assert_ne!(fingerprint(&config), two, "a longer file is a change");
    }
}

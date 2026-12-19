//! The font size chosen with Ctrl+= / Ctrl+- / Ctrl+wheel, kept so the next
//! window opens with it (`%APPDATA%\lytra-term\zoom`:
//! `<size in the config> <size chosen>`).

use std::path::{Path, PathBuf};

fn file() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("lytra-term").join("zoom"))
}

/// The size to start with, given the one in the config.
pub fn load(config_size: f32) -> f32 {
    file().map_or(config_size, |path| load_from(&path, config_size))
}

/// Remembers `size`, or forgets the last one if it is back to the config's.
pub fn save(config_size: f32, size: f32) {
    if let Some(path) = file()
        && let Err(err) = save_to(&path, config_size, size)
    {
        log::warn!("could not save the font size to {}: {err}", path.display());
    }
}

fn load_from(path: &Path, config_size: f32) -> f32 {
    let Ok(text) = std::fs::read_to_string(path) else { return config_size };
    let mut sizes = text.split_whitespace().map(str::parse::<f32>);
    match (sizes.next(), sizes.next()) {
        // Chosen over another size in the config: the newer setting wins.
        (Some(Ok(base)), Some(Ok(size))) if base == config_size && size.is_finite() => size,
        _ => config_size,
    }
}

fn save_to(path: &Path, config_size: f32, size: f32) -> std::io::Result<()> {
    if size == config_size {
        return match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{config_size} {size}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_size_until_reset_or_changed_in_the_config() {
        let dir = std::env::temp_dir().join(format!("lytra-term-zoom-{}", std::process::id()));
        let path = dir.join("zoom");
        assert_eq!(load_from(&path, 9.75), 9.75, "nothing saved yet");
        save_to(&path, 9.75, 8.75).expect("save");
        assert_eq!(load_from(&path, 9.75), 8.75);
        assert_eq!(load_from(&path, 12.0), 12.0, "the config has a new size");
        save_to(&path, 9.75, 9.75).expect("reset");
        assert!(!path.exists());
        save_to(&path, 9.75, 9.75).expect("reset twice");
        std::fs::write(&path, "9.75 NaN").expect("write");
        assert_eq!(load_from(&path, 9.75), 9.75, "damaged file");
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}

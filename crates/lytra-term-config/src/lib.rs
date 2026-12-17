//! User configuration for Lytra Term.
//!
//! The config lives in `<config dir>/lytra-term/config.toml`
//! (`%APPDATA%\lytra-term\config.toml` on Windows, `~/.config/lytra-term/config.toml`
//! on Linux, `~/Library/Application Support/lytra-term/config.toml` on macOS).
//! Every field is optional: whatever is missing falls back to the defaults.

mod theme;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use theme::{Preset, Theme};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("invalid config in {path}: {source}")]
    Parse { path: PathBuf, source: toml::de::Error },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub font: FontConfig,
    pub shell: ShellConfig,
    pub window: WindowConfig,
    pub scrollback: ScrollbackConfig,
    pub renderer: RendererConfig,
    pub theme: Theme,
}

/// How frames are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RendererBackend {
    /// Software rendering: ~9 MB, recommended.
    #[default]
    Cpu,
    /// GPU rendering: more memory (graphics driver), smoother on huge or
    /// high-refresh-rate screens.
    Gpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RendererConfig {
    pub backend: RendererBackend,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontConfig {
    /// Font family, looked up among the system fonts. "Hack" (the default,
    /// like Warp) ships with Lytra Term.
    pub family: String,
    /// Size in points.
    pub size: f32,
}

impl Default for FontConfig {
    fn default() -> Self {
        // 9.75 pt is 13 px at 96 DPI: the size Warp uses.
        Self { family: "Hack".into(), size: 9.75 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShellConfig {
    /// Program to run. `None` picks the platform default
    /// (PowerShell 7, then Windows PowerShell, on Windows; `$SHELL` elsewhere).
    pub program: Option<String>,
    pub args: Vec<String>,
    pub working_directory: Option<PathBuf>,
    /// Load Lytra Term's shell integration (command blocks, current folder in the
    /// tab title). Only PowerShell is supported for now.
    pub integration: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowConfig {
    /// Space between the window edge and the grid, in logical pixels.
    pub padding: f32,
    pub width: u32,
    pub height: u32,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self { program: None, args: Vec::new(), working_directory: None, integration: true }
    }
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self { padding: 16.0, width: 1000, height: 640 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScrollbackConfig {
    pub lines: usize,
    /// Lines moved per mouse-wheel notch.
    pub wheel_lines: u16,
}

impl Default for ScrollbackConfig {
    fn default() -> Self {
        Self { lines: 10_000, wheel_lines: 3 }
    }
}

impl Config {
    /// Path of the user config file, if the platform has a config directory.
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("lytra-term").join("config.toml"))
    }

    /// Parses a config from TOML text.
    pub fn from_toml(text: &str, path: &Path) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(|source| ConfigError::Parse { path: path.to_owned(), source })
    }

    /// Reads the config at `path`. A missing file is not an error: it yields
    /// the defaults.
    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text, path),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read { path: path.to_owned(), source }),
        }
    }

    /// Loads the user config, falling back to defaults (with a log line) on
    /// any error so a typo never prevents the terminal from opening.
    pub fn load_or_default() -> Self {
        let Some(path) = Self::default_path() else {
            return Self::default();
        };
        Self::load_from(&path).unwrap_or_else(|err| {
            log::warn!("{err}; using default settings");
            Self::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_gives_defaults() {
        let cfg = Config::from_toml("", Path::new("test.toml")).expect("valid");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn partial_file_overrides_only_given_fields() {
        let cfg = Config::from_toml(
            "[font]\nsize = 14.5\n[theme]\nbackground = \"#000000\"\n",
            Path::new("test.toml"),
        )
        .expect("valid");
        assert_eq!(cfg.font.size, 14.5);
        assert_eq!(cfg.font.family, FontConfig::default().family);
        assert_eq!(cfg.theme.background, lytra_term_core::Rgb::hex(0));
        assert_eq!(cfg.theme.foreground, Theme::default().foreground);
    }

    #[test]
    fn example_config_in_docs_is_valid() {
        let text = include_str!("../../../docs/config.example.toml");
        let cfg = Config::from_toml(text, Path::new("config.example.toml")).expect("valid");
        assert_eq!(cfg.theme, Theme::default(), "example theme matches the defaults");
    }

    #[test]
    fn renderer_defaults_to_cpu_and_accepts_gpu() {
        assert_eq!(Config::default().renderer.backend, RendererBackend::Cpu);
        let cfg = Config::from_toml("[renderer]\nbackend = \"gpu\"\n", Path::new("t.toml"))
            .expect("valid");
        assert_eq!(cfg.renderer.backend, RendererBackend::Gpu);
    }

    #[test]
    fn the_lytra_preset_can_be_picked_and_adjusted() {
        let cfg = Config::from_toml(
            "[theme]\npreset = \"lytra\"\naccent = \"#ff0000\"\n",
            Path::new("t.toml"),
        )
        .expect("valid");
        let lytra = Theme::preset(Preset::Lytra);
        assert_eq!(cfg.theme.background, lytra.background, "from the preset");
        assert_eq!(cfg.theme.accent, lytra_term_core::Rgb::hex(0xff0000), "overridden");
        assert_ne!(lytra, Theme::default());
        let err = Config::from_toml("[theme]\npreset = \"nope\"\n", Path::new("t.toml"));
        assert!(matches!(err, Err(ConfigError::Parse { .. })));
    }

    #[test]
    fn unknown_keys_are_reported() {
        let err = Config::from_toml("[font]\nsise = 3\n", Path::new("test.toml"));
        assert!(matches!(err, Err(ConfigError::Parse { .. })));
    }

    #[test]
    fn missing_file_gives_defaults() {
        let cfg = Config::load_from(Path::new("does/not/exist/config.toml")).expect("defaults");
        assert_eq!(cfg, Config::default());
    }
}

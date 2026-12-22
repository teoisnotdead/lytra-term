//! User configuration for Lytra Term.
//!
//! The config lives in `<config dir>/lytra-term/config.toml`
//! (`%APPDATA%\lytra-term\config.toml` on Windows, `~/.config/lytra-term/config.toml`
//! on Linux, `~/Library/Application Support/lytra-term/config.toml` on macOS).
//! Every field is optional: whatever is missing falls back to the defaults.
//!
//! Themes live next to it, one file per theme in `themes/<name>.toml`, and
//! `[theme] preset = "<name>"` picks one. [`watch`] tells when any of these
//! files changes, so the app can apply them without restarting.

mod edit;
mod watch;

use std::path::{Path, PathBuf};

use lytra_ui_theme::{FileError, Owner, Theme, ThemeError, ThemeFile, folder, parse_toml};
use serde::{Deserialize, Serialize};

pub use edit::Setting;
pub use watch::watch;

/// How the comments in the theme files call the app.
const OWNER: Owner = Owner { app: "Lytra Term", window: "la terminal" };

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error(transparent)]
    File(#[from] FileError),
    #[error(transparent)]
    Theme(#[from] ThemeError),
}

impl ConfigError {
    /// One line for a notice in the window, such as
    /// `config.toml, line 3: unknown field `sise``.
    pub fn summary(&self) -> String {
        match self {
            Self::File(err) => err.summary(),
            Self::Theme(err) => err.summary(),
        }
    }
}

/// The settings, with the theme already resolved to its colors.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Config {
    pub font: FontConfig,
    pub shell: ShellConfig,
    pub window: WindowConfig,
    pub scrollback: ScrollbackConfig,
    pub renderer: RendererConfig,
    /// The theme picked by name, if any, before single colors replace its own.
    pub theme_name: Option<String>,
    pub theme: Theme,
}

/// The config file as written: like [`Config`], but the theme is still a
/// name plus single colors.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ConfigFile {
    font: FontConfig,
    shell: ShellConfig,
    window: WindowConfig,
    scrollback: ScrollbackConfig,
    renderer: RendererConfig,
    theme: ThemeFile,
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
    /// tab title). For PowerShell, Bash and Zsh.
    pub integration: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowConfig {
    /// Space between the window edge and the grid, in logical pixels.
    pub padding: f32,
    pub width: u32,
    pub height: u32,
    /// How solid the background is, in percent: under 100, what is behind
    /// the window shows through. Text stays solid.
    pub opacity: u8,
    /// How much the panes without the focus fade into the background, in
    /// percent. 0 leaves them as they are.
    pub inactive_dim: u8,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self { program: None, args: Vec::new(), working_directory: None, integration: true }
    }
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self { padding: 16.0, width: 1000, height: 640, opacity: 100, inactive_dim: 20 }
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

    /// The folder with the theme files that go with the config at `path`.
    pub fn themes_dir(path: &Path) -> PathBuf {
        path.parent().unwrap_or(Path::new(".")).join("themes")
    }

    /// Parses a config from TOML text. Only built-in themes can be picked:
    /// see [`Config::load_from`] for theme files.
    pub fn from_toml(text: &str, path: &Path) -> Result<Self, ConfigError> {
        Self::parse(text, path, None)
    }

    fn parse(text: &str, path: &Path, themes: Option<&Path>) -> Result<Self, ConfigError> {
        let file: ConfigFile = parse_toml(text, path)?;
        Ok(Self {
            font: file.font,
            shell: file.shell,
            window: file.window,
            scrollback: file.scrollback,
            renderer: file.renderer,
            theme: file.theme.resolve(themes)?,
            theme_name: file.theme.preset,
        })
    }

    /// Reads the config at `path`, and the theme it picks from the themes
    /// folder next to it. A missing file is not an error: it yields the
    /// defaults.
    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text, path, Some(&Self::themes_dir(path))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(FileError::Read { path: path.to_owned(), source }.into()),
        }
    }

    /// Loads the user config. On any error it gives the defaults along with
    /// the error, so a typo never prevents the terminal from opening.
    pub fn load() -> (Self, Option<ConfigError>) {
        let Some(path) = Self::default_path() else {
            return (Self::default(), None);
        };
        match Self::load_from(&path) {
            Ok(config) => (config, None),
            Err(err) => {
                log::warn!("{err}; using default settings");
                (Self::default(), Some(err))
            }
        }
    }

    /// Writes the built-in themes to the themes folder next to the config
    /// at `path` when that folder does not exist yet, so they can be seen,
    /// changed and copied there.
    pub fn create_themes_dir(path: &Path) -> std::io::Result<()> {
        folder::create(&Self::themes_dir(path), OWNER)
    }

    /// The themes to pick from, by name: the built-in ones and then the files
    /// in the themes folder next to the config at `path`. Files with mistakes
    /// are left out.
    pub fn themes(path: &Path) -> Vec<(String, Theme)> {
        folder::list(&Self::themes_dir(path))
    }

    /// Writes `theme` to a new file in the themes folder next to the config
    /// at `path`, for the user to change, and returns its name.
    pub fn create_theme(path: &Path, theme: &Theme) -> Result<String, ConfigError> {
        Ok(folder::add(&Self::themes_dir(path), theme, OWNER)?)
    }

    /// The file of the theme called `name`, for the config at `path`.
    pub fn theme_path(path: &Path, name: &str) -> PathBuf {
        folder::path(&Self::themes_dir(path), name)
    }

    /// Writes a config file at `path` with every setting listed, commented
    /// out, unless there is one already.
    pub fn create_if_missing(path: &Path) -> std::io::Result<()> {
        if path.exists() {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, CONFIG_TEMPLATE)
    }
}

/// The config file written for those who have none: every setting, with
/// what it does, commented out.
const CONFIG_TEMPLATE: &str = include_str!("config.template.toml");

#[cfg(test)]
mod tests {
    use lytra_ui_theme::BUILTIN_THEMES;

    use super::*;

    /// A config folder of its own under the system temp folder.
    fn temp_config(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lytra-term-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("themes")).expect("temp dir");
        dir.join("config.toml")
    }

    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).expect("write");
    }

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
        assert_eq!(cfg.theme.background, lytra_ui_core::Rgb::hex(0));
        assert_eq!(cfg.theme.foreground, Theme::default().foreground);
    }

    #[test]
    fn example_config_in_docs_is_valid() {
        let text = include_str!("../../../docs/config.example.toml");
        let cfg = Config::from_toml(text, Path::new("config.example.toml")).expect("valid");
        assert_eq!(cfg.theme, Theme::default(), "example theme matches the defaults");
    }

    #[test]
    fn config_template_gives_defaults_and_lists_every_section() {
        // `key = value`, the key a lowercase word.
        let is_setting = |line: &str| {
            line.split_once(" = ").is_some_and(|(key, _)| {
                !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            })
        };
        let cfg = Config::from_toml(CONFIG_TEMPLATE, Path::new("config.toml")).expect("valid");
        assert_eq!(cfg, Config::default());
        for section in ["theme", "font", "window", "scrollback", "shell", "renderer"] {
            assert!(CONFIG_TEMPLATE.contains(&format!("[{section}]")), "[{section}] is listed");
        }
        // Each commented line turned on must still be valid.
        let all_on: String = CONFIG_TEMPLATE
            .lines()
            .map(|line| line.strip_prefix("# ").filter(|l| is_setting(l)).unwrap_or(line))
            .map(|line| format!("{line}\n"))
            .collect();
        Config::from_toml(&all_on, Path::new("config.toml")).expect("every setting is valid");
    }

    #[test]
    fn create_if_missing_keeps_an_existing_file() {
        let config = temp_config("create");
        Config::create_if_missing(&config).expect("created");
        assert_eq!(std::fs::read_to_string(&config).expect("read"), CONFIG_TEMPLATE);
        write(&config, "[font]\nsize = 12\n");
        Config::create_if_missing(&config).expect("kept");
        assert_eq!(std::fs::read_to_string(&config).expect("read"), "[font]\nsize = 12\n");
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
        let lytra = Theme::builtin("lytra").expect("built in");
        assert_eq!(cfg.theme.background, lytra.background, "from the preset");
        assert_eq!(cfg.theme.accent, lytra_ui_core::Rgb::hex(0xff0000), "overridden");
        assert_ne!(lytra, Theme::default());
        let err = Config::from_toml("[theme]\npreset = \"nope\"\n", Path::new("t.toml"));
        assert!(matches!(err, Err(ConfigError::Theme(ThemeError::Unknown { .. }))));
    }

    #[test]
    fn unknown_keys_are_reported_with_their_line() {
        let err = Config::from_toml("[font]\nsize = 12\nsise = 3\n", Path::new("dir/config.toml"))
            .expect_err("unknown key");
        assert!(
            matches!(err, ConfigError::File(FileError::Parse { line: Some(3), .. })),
            "{err:?}"
        );
        let summary = err.summary();
        assert!(summary.starts_with("config.toml, line 3: "), "{summary}");
        assert!(!summary.contains('\n'), "{summary}");
    }

    #[test]
    fn missing_file_gives_defaults() {
        let cfg = Config::load_from(Path::new("does/not/exist/config.toml")).expect("defaults");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn themes_are_read_from_the_themes_folder() {
        let config = temp_config("folder");
        let themes = Config::themes_dir(&config);
        // A theme of its own, starting from lytra.
        write(&themes.join("mine.toml"), "preset = \"lytra\"\nbackground = \"#101010\"\n");
        write(&config, "[theme]\npreset = \"mine\"\naccent = \"#00ff00\"\n");
        let cfg = Config::load_from(&config).expect("valid");
        let lytra = Theme::builtin("lytra").expect("built in");
        assert_eq!(cfg.theme.background, lytra_ui_core::Rgb::hex(0x101010), "from mine.toml");
        assert_eq!(cfg.theme.foreground, lytra.foreground, "from lytra");
        assert_eq!(cfg.theme.accent, lytra_ui_core::Rgb::hex(0x00ff00), "from config.toml");

        // A file named like a built-in theme replaces it.
        write(&themes.join("dark.toml"), "preset = \"dark\"\nforeground = \"#123456\"\n");
        write(&config, "[theme]\npreset = \"dark\"\n");
        let cfg = Config::load_from(&config).expect("valid");
        assert_eq!(cfg.theme.foreground, lytra_ui_core::Rgb::hex(0x123456));
        assert_eq!(cfg.theme.background, Theme::default().background);
    }

    #[test]
    fn themes_to_pick_from() {
        let config = temp_config("list");
        let themes = Config::themes_dir(&config);
        write(&themes.join("mine.toml"), "background = \"#101010\"\n");
        write(&themes.join("bad.toml"), "accent = \"violet\"\n");
        write(&themes.join("dark.toml"), "background = \"#202020\"\n");
        let found = Config::themes(&config);
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["dark", "lytra", "light", "ember", "mine"]);
        assert_eq!(found[0].1.background, lytra_ui_core::Rgb::hex(0x202020), "its file");
    }

    #[test]
    fn a_new_theme_is_a_copy_with_a_name_of_its_own() {
        let config = temp_config("new-theme");
        std::fs::remove_dir_all(Config::themes_dir(&config)).expect("remove");
        let mut theme = Theme::builtin("ember").expect("built in");
        theme.accent = lytra_ui_core::Rgb::hex(0x00ff00);
        assert_eq!(Config::create_theme(&config, &theme).expect("created"), "my-theme");
        assert_eq!(
            Config::create_theme(&config, &Theme::default()).expect("created"),
            "my-theme-2"
        );
        let found = Config::themes(&config);
        assert_eq!(
            found[BUILTIN_THEMES.len()..],
            [("my-theme".to_owned(), theme.clone()), ("my-theme-2".to_owned(), Theme::default())]
        );
        let picked = Config::change(&config, &[Setting::Theme("my-theme".into())]).expect("valid");
        assert_eq!(picked.theme, theme);
    }

    #[test]
    fn theme_mistakes_are_reported() {
        let config = temp_config("mistakes");
        let themes = Config::themes_dir(&config);
        write(&themes.join("a.toml"), "preset = \"b\"\n");
        write(&themes.join("b.toml"), "preset = \"a\"\n");
        write(&config, "[theme]\npreset = \"a\"\n");
        assert!(matches!(
            Config::load_from(&config),
            Err(ConfigError::Theme(ThemeError::Loop { .. }))
        ));

        write(&themes.join("bad.toml"), "accent = \"violet\"\n");
        write(&config, "[theme]\npreset = \"bad\"\n");
        let err = Config::load_from(&config).expect_err("bad color");
        assert!(err.summary().starts_with("bad.toml, line 1: "), "{}", err.summary());

        write(&config, "[theme]\npreset = \"../config\"\n");
        assert!(matches!(
            Config::load_from(&config),
            Err(ConfigError::Theme(ThemeError::Unknown { .. }))
        ));
    }

    #[test]
    fn written_themes_read_back_the_same() {
        let config = temp_config("written");
        std::fs::remove_dir_all(Config::themes_dir(&config)).expect("remove");
        Config::create_themes_dir(&config).expect("create");
        for name in BUILTIN_THEMES {
            let path = Config::themes_dir(&config).join(format!("{name}.toml"));
            let text = std::fs::read_to_string(path).expect("written");
            let file: ThemeFile = parse_toml(&text, Path::new("t.toml")).expect("valid");
            assert_eq!(file.apply(Theme::default()), Theme::builtin(name).expect("built in"));
        }
    }
}

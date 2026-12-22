//! Changing single settings in the config file, for the settings page. The
//! rest of the file, comments included, stays as its owner wrote it.

use std::path::{Path, PathBuf};

use lytra_ui_theme::{FileError, line_of};
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value};

use crate::{CONFIG_TEMPLATE, Config, ConfigError, RendererBackend};

/// A setting and the value to give it. `None` goes back to the default.
#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    /// The theme's name.
    Theme(String),
    FontFamily(String),
    /// In points.
    FontSize(f32),
    Padding(f32),
    WindowSize {
        width: u32,
        height: u32,
    },
    /// Of the background, in percent.
    Opacity(u8),
    /// Of the panes without the focus, in percent.
    InactiveDim(u8),
    ScrollbackLines(usize),
    WheelLines(u16),
    /// `args` go with the program: without one they mean nothing.
    Shell {
        program: Option<String>,
        args: Vec<String>,
    },
    WorkingDirectory(Option<PathBuf>),
    Integration(bool),
    Backend(RendererBackend),
}

impl Setting {
    /// The section it is in, and its keys with their new values.
    fn entries(&self) -> (&'static str, Vec<(&'static str, Option<Value>)>) {
        let int = |n: i64| Some(Value::from(n));
        match self {
            Self::Theme(name) => ("theme", vec![("preset", Some(name.as_str().into()))]),
            Self::FontFamily(family) => ("font", vec![("family", Some(family.as_str().into()))]),
            Self::FontSize(size) => ("font", vec![("size", Some(f64::from(*size).into()))]),
            Self::Padding(padding) => {
                ("window", vec![("padding", Some(f64::from(*padding).into()))])
            }
            Self::WindowSize { width, height } => (
                "window",
                vec![("width", int(i64::from(*width))), ("height", int(i64::from(*height)))],
            ),
            Self::Opacity(percent) => ("window", vec![("opacity", int(i64::from(*percent)))]),
            Self::InactiveDim(percent) => {
                ("window", vec![("inactive_dim", int(i64::from(*percent)))])
            }
            Self::ScrollbackLines(lines) => {
                ("scrollback", vec![("lines", int(i64::try_from(*lines).unwrap_or(i64::MAX)))])
            }
            Self::WheelLines(lines) => {
                ("scrollback", vec![("wheel_lines", int(i64::from(*lines)))])
            }
            Self::Shell { program, args } => {
                let args = (program.is_some() && !args.is_empty())
                    .then(|| args.iter().map(String::as_str).collect::<Array>().into());
                let program = program.as_deref().map(Value::from);
                ("shell", vec![("program", program), ("args", args)])
            }
            Self::WorkingDirectory(folder) => {
                let folder = folder.as_ref().map(|f| Value::from(f.display().to_string()));
                ("shell", vec![("working_directory", folder)])
            }
            Self::Integration(on) => ("shell", vec![("integration", Some((*on).into()))]),
            Self::Backend(backend) => {
                let name = match backend {
                    RendererBackend::Cpu => "cpu",
                    RendererBackend::Gpu => "gpu",
                };
                ("renderer", vec![("backend", Some(name.into()))])
            }
        }
    }
}

impl Config {
    /// Writes `settings` in the config file at `path`, creating it if there
    /// is none, and returns the settings as they are now. A file that has a
    /// mistake, or would have one, is left alone.
    pub fn change(path: &Path, settings: &[Setting]) -> Result<Self, ConfigError> {
        let mut text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => CONFIG_TEMPLATE.to_owned(),
            Err(source) => return Err(FileError::Read { path: path.to_owned(), source }.into()),
        };
        for setting in settings {
            text = with_setting(&text, path, setting)?;
        }
        let config = Self::parse(&text, path, Some(&Self::themes_dir(path)))?;
        let written = match path.parent() {
            Some(dir) => std::fs::create_dir_all(dir),
            None => Ok(()),
        };
        written
            .and_then(|()| std::fs::write(path, text))
            .map_err(|source| FileError::Write { path: path.to_owned(), source })?;
        Ok(config)
    }
}

/// The config in `text` with `setting` changed.
fn with_setting(text: &str, path: &Path, setting: &Setting) -> Result<String, ConfigError> {
    let mut doc: DocumentMut = text.parse().map_err(|err: toml_edit::TomlError| {
        let line = err.span().map(|span| line_of(text, span.start));
        let source = Box::new(serde::de::Error::custom(err.message()));
        FileError::Parse { path: path.to_owned(), line, source }
    })?;
    let (section, entries) = setting.entries();
    let table = doc.entry(section).or_insert_with(|| Item::Table(Table::new()));
    // Something else with that name: reading the result reports it.
    if let Some(table) = table.as_table_like_mut() {
        for (key, value) in entries {
            set(table, key, value);
        }
    }
    Ok(doc.to_string())
}

fn set(table: &mut dyn TableLike, key: &str, value: Option<Value>) {
    let Some(mut value) = value else {
        table.remove(key);
        return;
    };
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            // The spaces around it and the comment after it.
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        None => {
            table.insert(key, Item::Value(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(text: &str, setting: &Setting) -> String {
        let text = with_setting(text, Path::new("config.toml"), setting).expect("valid");
        Config::from_toml(&text, Path::new("config.toml")).expect("still valid");
        text
    }

    #[test]
    fn only_the_setting_changes() {
        let text = "# mine\n[font]\nsize = 9.75  # small\nfamily = \"Hack\"\n\n# end\n";
        assert_eq!(
            changed(text, &Setting::FontSize(12.0)),
            "# mine\n[font]\nsize = 12.0  # small\nfamily = \"Hack\"\n\n# end\n"
        );
    }

    #[test]
    fn goes_under_its_section_in_the_file_we_write() {
        let text = changed(CONFIG_TEMPLATE, &Setting::Theme("lytra".into()));
        assert!(text.contains("[theme]\npreset = \"lytra\"\n"), "{text}");
        let comments = |text: &str| text.lines().filter(|l| l.starts_with('#')).count();
        assert_eq!(comments(&text), comments(CONFIG_TEMPLATE));
    }

    #[test]
    fn every_setting_reads_back() {
        let read = |setting: &Setting| {
            Config::from_toml(&changed("", setting), Path::new("t.toml")).expect("valid")
        };
        assert_eq!(read(&Setting::FontFamily("Consolas".into())).font.family, "Consolas");
        assert_eq!(read(&Setting::Padding(8.0)).window.padding, 8.0);
        let window = read(&Setting::WindowSize { width: 1200, height: 700 }).window;
        assert_eq!((window.width, window.height), (1200, 700));
        assert_eq!(read(&Setting::Opacity(85)).window.opacity, 85);
        assert_eq!(read(&Setting::InactiveDim(0)).window.inactive_dim, 0);
        assert_eq!(read(&Setting::ScrollbackLines(500)).scrollback.lines, 500);
        assert_eq!(read(&Setting::WheelLines(5)).scrollback.wheel_lines, 5);
        assert!(!read(&Setting::Integration(false)).shell.integration);
        let gpu = Setting::Backend(RendererBackend::Gpu);
        assert_eq!(read(&gpu).renderer.backend, RendererBackend::Gpu);
        let folder = PathBuf::from(r"C:\some folder\ñ");
        let shell = read(&Setting::WorkingDirectory(Some(folder.clone()))).shell;
        assert_eq!(shell.working_directory, Some(folder));
    }

    #[test]
    fn the_default_shell_takes_no_lines() {
        let bash = Setting::Shell { program: Some(r"C:\Git\bash.exe".into()), args: vec![] };
        let text = "[shell]\nprogram = \"pwsh\"\nargs = [\"-NoLogo\"]\nintegration = true\n";
        let with_bash = changed(text, &bash);
        assert!(with_bash.contains("bash.exe") && !with_bash.contains("args"), "{with_bash}");
        let default = Setting::Shell { program: None, args: vec!["-x".into()] };
        assert_eq!(changed(&with_bash, &default), "[shell]\nintegration = true\n");
    }

    #[test]
    fn a_file_with_a_mistake_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("lytra-term-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        let bigger = Setting::FontSize(12.0);

        let config = Config::change(&path, std::slice::from_ref(&bigger)).expect("created");
        assert_eq!(config.font.size, 12.0);
        assert_eq!(Config::load_from(&path).expect("valid"), config);

        for (text, line) in [("[font\nsize = 9\n", 1), ("[font]\nsise = 9\n", 2), ("font = 3\n", 1)]
        {
            std::fs::write(&path, text).expect("write");
            let err = Config::change(&path, std::slice::from_ref(&bigger)).expect_err("mistake");
            // An added line may push the mistake one down.
            let ConfigError::File(FileError::Parse { line: Some(at), .. }) = err else {
                panic!("{err:?}")
            };
            assert!((line..=line + 1).contains(&at), "{text}: line {at}");
            assert_eq!(std::fs::read_to_string(&path).expect("read"), text);
        }

        // A theme that is gone can be fixed by picking another.
        std::fs::write(&path, "[theme]\npreset = \"gone\"\n").expect("write");
        assert!(Config::change(&path, std::slice::from_ref(&bigger)).is_err());
        Config::change(&path, &[Setting::Theme("lytra".into()), Setting::InactiveDim(5)])
            .expect("fixed");
        let config = Config::load_from(&path).expect("valid");
        assert_eq!((config.theme_name.as_deref(), config.window.inactive_dim), (Some("lytra"), 5));
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}

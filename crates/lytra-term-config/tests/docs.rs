//! The documentation (`docs/site`) tells every setting there is, with its
//! default, in every language, and its examples can be copied.

use std::collections::BTreeSet;
use std::path::Path;

use lytra_term_config::{Config, RendererConfig, ShellConfig, WindowConfig};
use lytra_term_config::{FontConfig, ScrollbackConfig};
use lytra_ui_theme::Theme;
use serde::Serialize;
use toml::{Table, Value};

/// A page in each language.
macro_rules! page {
    ($name:literal) => {
        [
            include_str!(concat!("../../../docs/site/src/content/docs/", $name)),
            include_str!(concat!("../../../docs/site/src/content/docs/es/", $name)),
        ]
    };
}

const SETTINGS: [&str; 2] = page!("configuration.md");
const THEMES: [&str; 2] = page!("themes.mdx");
const SHELLS: [&str; 2] = page!("shells.md");

fn table(section: impl Serialize) -> Table {
    Table::try_from(section).expect("a table")
}

/// `value` as it is written in the file.
fn written(value: &Value) -> String {
    match value {
        Value::String(text) => format!("{text:?}"),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => format!("{number:?}"),
        Value::Boolean(on) => on.to_string(),
        Value::Array(list) if list.is_empty() => "[]".to_owned(),
        other => panic!("no default is like {other:?}"),
    }
}

/// The text under the headings that start with `marks`, by what they name:
/// "### `size`" is "size".
fn sections<'a>(text: &'a str, marks: &str) -> Vec<(&'a str, &'a str)> {
    let start = format!("\n{marks} `");
    text.split(start.as_str())
        .skip(1)
        .filter_map(|part| part.split_once('`'))
        .map(|(name, body)| (name, body.split("\n## ").next().unwrap_or(body)))
        .collect()
}

#[test]
fn every_setting_is_there_with_its_default() {
    // Empty: those whose default is not a value, but depends on the system.
    let shell = ShellConfig {
        program: Some(String::new()),
        working_directory: Some("".into()),
        ..ShellConfig::default()
    };
    let settings = [
        ("theme", Table::from_iter([("preset".to_owned(), "dark".into())])),
        ("font", table(FontConfig::default())),
        ("window", table(WindowConfig::default())),
        ("scrollback", table(ScrollbackConfig::default())),
        ("shell", table(shell)),
        ("renderer", table(RendererConfig::default())),
    ];
    for text in SETTINGS {
        let text = text.replace("\r\n", "\n");
        let pages = sections(&text, "##");
        let names: Vec<_> = pages.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, settings.each_ref().map(|(name, _)| format!("[{name}]")));

        for ((section, keys), (_, page)) in settings.iter().zip(&pages) {
            let documented = sections(page, "###");
            let names: BTreeSet<_> = documented.iter().map(|(name, _)| *name).collect();
            assert_eq!(names, keys.keys().map(String::as_str).collect(), "[{section}]");
            for (name, body) in documented {
                let default = written(&keys[name]);
                if default != "\"\"" {
                    let cell = format!("\n| `{default}` | ");
                    assert!(body.contains(&cell), "[{section}] {name}: its default is {default}");
                }
            }
        }
    }
}

#[test]
fn every_color_of_a_theme_is_there() {
    for key in table(Theme::default()).keys() {
        let row = format!("| `{key}` | ");
        assert!(THEMES.iter().all(|text| text.contains(&row)), "{key}");
    }
}

#[test]
fn examples_can_be_copied() {
    let mut examples = 0;
    for text in [SETTINGS, THEMES, SHELLS].into_iter().flatten() {
        let text = text.replace("\r\n", "\n");
        for block in text.split("```toml title=\"").skip(1) {
            let (file, rest) = block.split_once("\"\n").expect("a title");
            let example = rest.split("```").next().expect("an end");
            // A theme file has what goes in the config's [theme].
            let example = match file {
                "config.toml" => example.to_owned(),
                _ => format!("[theme]\n{example}"),
            };
            Config::from_toml(&example, Path::new(file)).expect(&example);
            examples += 1;
        }
    }
    assert!(examples > 30, "{examples}");
}

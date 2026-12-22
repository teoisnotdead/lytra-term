//! The settings tab: a page with every setting that has a control for it.
//!
//! The page knows nothing about any setting in particular beyond [`rows`]:
//! each control carries the [`Setting`] it would write, and hands it over
//! when used. The app writes it to the config file, applies it and calls
//! [`SettingsPage::update`], so the page always shows what is in use.
//! Sizes are fixed, so layout and hit testing are pure; only
//! [`SettingsPage::paint`] draws.

use std::path::{Path, PathBuf};

use lytra_term_config::{Config, RendererBackend, Setting};
use lytra_term_terminal::{InstalledShell, ShellCommand};
use lytra_ui_core::{Rect, Rgb};
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_theme::{BUILTIN_THEMES, Theme};
use lytra_ui_widgets::icons;
use lytra_ui_widgets::tooltip::Tip;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Sizes in logical pixels (multiplied by the display scale).
const MAX_WIDTH: f32 = 760.0;
const MARGIN: f32 = 28.0;
const TITLE_HEIGHT: f32 = 34.0;
const HEADING_HEIGHT: f32 = 46.0;
const ROW_HEIGHT: f32 = 60.0;
const CONTROL_WIDTH: f32 = 230.0;
const CONTROL_HEIGHT: f32 = 32.0;
const STEPPER_WIDTH: f32 = 138.0;
const SWITCH_WIDTH: f32 = 40.0;
const SWITCH_HEIGHT: f32 = 22.0;
const FILE_BUTTON_WIDTH: f32 = 140.0;
const DOCS_WIDTH: f32 = 124.0;
const RESET_ALL_WIDTH: f32 = 84.0;
/// What the title takes; the buttons go below it if there is no room left.
const TITLE_WIDTH: f32 = 100.0;
/// Between a control and the arrow that resets it.
const RESET_GAP: f32 = 4.0;
const CARD_WIDTH: f32 = 152.0;
const CARD_HEIGHT: f32 = 94.0;
const CARD_NAME_HEIGHT: f32 = 28.0;
const CARD_GAP: f32 = 12.0;
/// The label above the theme cards.
const CARDS_TOP: f32 = 54.0;
const OPTION_HEIGHT: f32 = 30.0;
const LIST_PAD: f32 = 4.0;
/// Options in view at once in an open list; the rest scroll.
const LIST_ROWS: usize = 9;
const RADIUS: f32 = 7.0;
/// Scrolled by one line of the wheel.
const LINE: f32 = 20.0;

const PX_PER_PT: f32 = 96.0 / 72.0;

/// What there is to pick from on this system.
#[derive(Debug, Default)]
pub struct Catalog {
    pub themes: Vec<(String, Theme)>,
    pub fonts: Vec<String>,
    pub shells: Vec<InstalledShell>,
    pub default_shell: Option<ShellCommand>,
    /// Whether there is documentation to open.
    pub docs: bool,
}

/// What the page shows, besides the catalog.
#[derive(Debug)]
pub struct Current<'a> {
    pub config: &'a Config,
    /// In points: Ctrl+= may have changed it from the config's.
    pub font_size: f32,
    /// Size of the window, in logical pixels, unless it is maximized.
    pub window: Option<(u32, u32)>,
    /// The folder of the terminal last in view.
    pub folder: Option<PathBuf>,
}

#[derive(Debug)]
struct Row {
    /// Starts a group with this title.
    heading: Option<&'static str>,
    label: &'static str,
    help: &'static str,
    control: Control,
    /// How to go back to the default; `None` when it is there already.
    reset: Option<Reset>,
}

#[derive(Debug)]
struct Reset {
    setting: Setting,
    /// The default, as its control shows it.
    name: String,
}

#[derive(Debug)]
enum Control {
    /// Themes, each with a picture of it, and one more card to create
    /// another.
    Cards {
        cards: Vec<(String, Theme)>,
        selected: Option<usize>,
    },
    /// A button that opens a list.
    Choice {
        options: Vec<(String, Setting)>,
        selected: usize,
    },
    /// A value between - and +; no setting at its limit.
    Stepper {
        value: String,
        less: Option<Setting>,
        more: Option<Setting>,
    },
    Switch {
        on: bool,
        toggled: Setting,
    },
}

/// What is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// The button that opens the config file.
    OpenFile,
    /// The button that opens the documentation.
    OpenDocs,
    /// The button that resets every setting.
    ResetAll,
    /// The arrow that resets the setting of a row.
    Reset(usize),
    /// A theme: row and card.
    Card(usize, usize),
    /// The pencil of a theme of the user's: row and card.
    EditCard(usize, usize),
    /// The card that creates a theme.
    NewCard(usize),
    /// The button of a list, or a switch.
    Control(usize),
    Less(usize),
    More(usize),
    /// An entry of the open list.
    Option(usize),
    /// Between the entries of the open list.
    List,
}

/// What a click or a key asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Change(Setting),
    OpenFile,
    /// The documentation, in the browser.
    OpenDocs,
    /// Every setting back to its default, once the person agrees.
    ResetAll,
    /// A new theme, a copy of the one in use.
    CreateTheme,
    /// Opens the file of the theme with this name.
    EditTheme(String),
}

/// The open list.
#[derive(Debug, Clone, Copy)]
struct List {
    row: usize,
    /// First option in view.
    first: usize,
    /// The one Enter picks, which the arrows and the pointer move.
    marked: usize,
}

#[derive(Debug, Default)]
pub struct SettingsPage {
    pub catalog: Catalog,
    rows: Vec<Row>,
    /// How far down it is scrolled, in physical pixels.
    scroll: f32,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    list: Option<List>,
    /// The row the keyboard is on, once it is used.
    focus: Option<usize>,
}

#[derive(Debug, Default)]
struct RowRects {
    heading: Option<Rect>,
    row: Rect,
    control: Rect,
    /// The arrow, when the setting is not the default.
    reset: Option<Rect>,
    /// The themes, and the card to create another at the end.
    cards: Vec<Rect>,
}

/// Where everything goes, scrolling included.
#[derive(Debug, Default)]
pub struct Layout {
    title: Rect,
    file_button: Rect,
    /// Only when this build has the documentation.
    docs_button: Option<Rect>,
    /// Only when there is something to reset.
    reset_all: Option<Rect>,
    rows: Vec<RowRects>,
    /// Height of the whole page.
    total: f32,
    /// The open list and how many options fit in it.
    list: Option<(Rect, usize)>,
}

/// The settings, in order, with the control of each.
fn rows(catalog: &Catalog, now: &Current<'_>) -> Vec<Row> {
    let config = now.config;
    let row = |heading, label, help, control, reset| Row { heading, label, help, control, reset };
    let default = Config::default();
    let default_theme = "dark";

    let theme = config.theme_name.as_deref().unwrap_or(default_theme);
    let themes = Control::Cards {
        cards: catalog.themes.clone(),
        selected: catalog.themes.iter().position(|(name, _)| name == theme),
    };

    let family = &config.font.family;
    let fonts = catalog.fonts.iter().map(|f| (f.clone(), Setting::FontFamily(f.clone())));
    let fonts = choice(fonts, (family.clone(), Setting::FontFamily(family.clone())));

    // In whole pixels, which look sharper and are what people compare.
    let in_px = |points: f32| (points * PX_PER_PT).round();
    let px = in_px(now.font_size);
    let size =
        stepper(format!("{px} px"), px, 1.0, 8.0..=64.0, |px| Setting::FontSize(px / PX_PER_PT));

    let shell = shell_choice(catalog, config);
    let folder = folder_choice(config, now.folder.as_deref());

    let lines = config.scrollback.lines;
    let lines = choice(
        [1_000, 10_000, 50_000, 100_000].map(|n| (thousands(n), Setting::ScrollbackLines(n))),
        (thousands(lines), Setting::ScrollbackLines(lines)),
    );
    let wheel = config.scrollback.wheel_lines;
    let unit = if wheel == 1 { "line" } else { "lines" };
    let wheel = stepper(format!("{wheel} {unit}"), f32::from(wheel), 1.0, 1.0..=20.0, |lines| {
        Setting::WheelLines(lines as u16)
    });

    let padding = config.window.padding;
    let padding = stepper(format!("{padding} px"), padding, 4.0, 0.0..=64.0, Setting::Padding);
    let opacity = config.window.opacity.min(100);
    // With the graphics card it does nothing.
    let opacity_help = match config.renderer.backend {
        RendererBackend::Cpu => "Under 100%, what is behind the window shows through",
        RendererBackend::Gpu => "Only when drawn by the processor (see below)",
    };
    let opacity =
        stepper(format!("{opacity}%"), f32::from(opacity), 5.0, 20.0..=100.0, |percent| {
            Setting::Opacity(percent as u8)
        });
    let dim = config.window.inactive_dim.min(100);
    let shown = if dim == 0 { "Off".to_owned() } else { format!("{dim}%") };
    let dim_control = stepper(shown, f32::from(dim), 5.0, 0.0..=80.0, |percent| {
        Setting::InactiveDim(percent as u8)
    });
    let size_of = |(width, height): (u32, u32)| Setting::WindowSize { width, height };
    let window = (config.window.width, config.window.height);
    let named = |(w, h): (u32, u32), what: &str| (format!("{w} × {h}{what}"), size_of((w, h)));
    let default_window = (default.window.width, default.window.height);
    let sizes = std::iter::once(named(default_window, " (default)"))
        .chain(now.window.filter(|w| *w != default_window).map(|w| named(w, " (as it is now)")));
    let window = choice(sizes, named(window, ""));
    let drawing = choice(
        [
            ("Processor".to_owned(), Setting::Backend(RendererBackend::Cpu)),
            ("Graphics card".to_owned(), Setting::Backend(RendererBackend::Gpu)),
        ],
        (String::new(), Setting::Backend(config.renderer.backend)),
    );

    let integration = config.shell.integration;

    let reset = |changed: bool, setting, name: String| changed.then_some(Reset { setting, name });
    let theme_reset = reset(
        theme != default_theme,
        Setting::Theme(default_theme.into()),
        title_case(default_theme),
    );
    let font_reset = choice_reset(&fonts, Setting::FontFamily(default.font.family.clone()));
    let default_px = in_px(default.font.size);
    let size_reset =
        reset(px != default_px, Setting::FontSize(default.font.size), format!("{default_px} px"));
    let was = &default.window;
    let padding_reset = reset(
        config.window.padding != was.padding,
        Setting::Padding(was.padding),
        format!("{} px", was.padding),
    );
    let opacity_reset = reset(
        config.window.opacity.min(100) != was.opacity,
        Setting::Opacity(was.opacity),
        format!("{}%", was.opacity),
    );
    let dim_reset = reset(
        dim != was.inactive_dim,
        Setting::InactiveDim(was.inactive_dim),
        format!("{}%", was.inactive_dim),
    );
    let shell_reset = choice_reset(&shell, Setting::Shell { program: None, args: Vec::new() });
    let folder_reset = choice_reset(&folder, Setting::WorkingDirectory(None));
    let on = default.shell.integration;
    let integration_reset = reset(
        integration != on,
        Setting::Integration(on),
        if on { "on" } else { "off" }.to_owned(),
    );
    let lines_reset = choice_reset(&lines, Setting::ScrollbackLines(default.scrollback.lines));
    let steps = default.scrollback.wheel_lines;
    let wheel_reset = reset(
        config.scrollback.wheel_lines != steps,
        Setting::WheelLines(steps),
        format!("{steps} lines"),
    );
    let window_reset = choice_reset(&window, size_of(default_window));
    let drawing_reset = choice_reset(&drawing, Setting::Backend(default.renderer.backend));
    vec![
        row(
            Some("Appearance"),
            "Theme",
            "New theme makes a copy of the one in use, for you to change",
            themes,
            theme_reset,
        ),
        row(None, "Font", "Monospace fonts installed on this computer", fonts, font_reset),
        row(None, "Font size", "Also with Ctrl + mouse wheel", size, size_reset),
        row(None, "Margin", "Space around the text of the terminal", padding, padding_reset),
        row(None, "Background opacity", opacity_help, opacity, opacity_reset),
        row(
            None,
            "Darken inactive panes",
            "When a tab is split, how much darker the panes you are not using look",
            dim_control,
            dim_reset,
        ),
        row(Some("Terminal"), "Shell", "For new tabs and panes", shell, shell_reset),
        row(None, "Starting folder", "Where the first tab opens", folder, folder_reset),
        row(
            None,
            "Command blocks and input box",
            "In PowerShell, Bash and Zsh; for new tabs and panes",
            Control::Switch { on: integration, toggled: Setting::Integration(!integration) },
            integration_reset,
        ),
        row(
            None,
            "History",
            "Lines kept above the screen, for new tabs and panes",
            lines,
            lines_reset,
        ),
        row(None, "Mouse wheel", "How far each step scrolls", wheel, wheel_reset),
        row(Some("Window"), "Size", "When a window opens", window, window_reset),
        row(
            None,
            "Drawn by",
            "The graphics card suits 4K screens, but takes more memory. Needs a restart",
            drawing,
            drawing_reset,
        ),
    ]
}

/// A list of `options` with `current` picked, added first if it is not one.
fn choice(
    options: impl IntoIterator<Item = (String, Setting)>,
    current: (String, Setting),
) -> Control {
    let mut options: Vec<(String, Setting)> = options.into_iter().collect();
    let selected = options.iter().position(|(_, setting)| *setting == current.1);
    if selected.is_none() {
        options.insert(0, current);
    }
    Control::Choice { options, selected: selected.unwrap_or(0) }
}

/// How the list `control` goes back to `default`, unless it is there.
fn choice_reset(control: &Control, default: Setting) -> Option<Reset> {
    let Control::Choice { options, selected } = control else { return None };
    if options.get(*selected).is_some_and(|(_, setting)| *setting == default) {
        return None;
    }
    let name = options
        .iter()
        .find(|(_, setting)| *setting == default)
        .map_or("the default", |o| o.0.strip_suffix(" (default)").unwrap_or(&o.0));
    Some(Reset { name: name.to_owned(), setting: default })
}

fn stepper(
    shown: String,
    value: f32,
    step: f32,
    range: std::ops::RangeInclusive<f32>,
    setting: impl Fn(f32) -> Setting,
) -> Control {
    let (min, max) = (*range.start(), *range.end());
    Control::Stepper {
        value: shown,
        less: (value > min).then(|| setting((value - step).max(min))),
        more: (value < max).then(|| setting((value + step).min(max))),
    }
}

fn shell_choice(catalog: &Catalog, config: &Config) -> Control {
    let default = Setting::Shell { program: None, args: Vec::new() };
    let is_default = |shell: &ShellCommand| {
        catalog.default_shell.as_ref().is_some_and(|d| d.same_program(shell))
    };
    let setting = |shell: &ShellCommand| {
        if is_default(shell) {
            return default.clone();
        }
        Setting::Shell { program: Some(shell.program.clone()), args: shell.args.clone() }
    };
    let options = catalog.shells.iter().map(|s| (s.name.clone(), setting(&s.command)));
    let current = match &config.shell.program {
        None => {
            let name = catalog.default_shell.as_ref().map(ShellCommand::display_name);
            (name.unwrap_or_else(|| "The system's".to_owned()), default.clone())
        }
        Some(program) => {
            let command = ShellCommand::new(program.clone(), config.shell.args.clone());
            // Picked with other arguments, it is still that shell.
            match catalog.shells.iter().find(|s| s.command.same_program(&command)) {
                Some(shell) => (shell.name.clone(), setting(&shell.command)),
                None => {
                    let ShellCommand { program, args, .. } = command.clone();
                    (command.display_name(), Setting::Shell { program: Some(program), args })
                }
            }
        }
    };
    choice(options, current)
}

fn folder_choice(config: &Config, last: Option<&Path>) -> Control {
    let configured = config.shell.working_directory.as_deref();
    let home = dirs::home_dir();
    let named = |folder: &Path| {
        (short_path(folder, home.as_deref()), Setting::WorkingDirectory(Some(folder.to_owned())))
    };
    let default = ("Home (~)".to_owned(), Setting::WorkingDirectory(None));
    let last = last.filter(|&folder| Some(folder) != home.as_deref());
    choice(
        std::iter::once(default.clone()).chain(last.map(named)),
        configured.map_or(default, named),
    )
}

/// `folder` with the home folder as `~`.
fn short_path(folder: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => folder.display().to_string(),
    }
}

/// `10000` as `10,000`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Whether the theme called `name` is one of the user's, with a file to edit.
fn is_own(name: &str) -> bool {
    !BUILTIN_THEMES.contains(&name)
}

/// Where the pencil of a card is.
fn pencil_rect(card: Rect, scale: f32) -> Rect {
    let side = (CARD_NAME_HEIGHT * scale).round();
    Rect::new(card.x + card.w - side, card.y + card.h - side, side, side)
}

/// A theme's file name as a title: `my-theme` is "My theme".
fn title_case(name: &str) -> String {
    let name = name.replace(['-', '_'], " ");
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

impl SettingsPage {
    pub fn new(catalog: Catalog) -> Self {
        Self { catalog, ..Self::default() }
    }

    /// Shows the settings as they are now.
    pub fn update(&mut self, now: &Current<'_>) {
        self.rows = rows(&self.catalog, now);
        // The open list may have fewer options now.
        if let Some(list) = &mut self.list {
            match self.rows.get(list.row).map(|row| &row.control) {
                Some(Control::Choice { options, .. }) => {
                    list.marked = list.marked.min(options.len().saturating_sub(1));
                    list.first = list.first.min(options.len().saturating_sub(LIST_ROWS));
                }
                _ => self.list = None,
            }
        }
    }

    /// The settings that are not the default: the name of each one and how to
    /// put it back.
    pub fn resets(&self) -> impl Iterator<Item = (&'static str, &Setting)> {
        self.rows.iter().filter_map(|row| Some((row.label, &row.reset.as_ref()?.setting)))
    }

    fn reset(&self, row: usize) -> Option<Outcome> {
        let reset = self.rows.get(row)?.reset.as_ref()?;
        Some(Outcome::Change(reset.setting.clone()))
    }

    /// What the arrow under the pointer does.
    pub fn tip(&self, area: Rect, scale: f32) -> Option<Tip> {
        let Some(Hit::Reset(row)) = self.hover else { return None };
        let anchor = self.layout(area, scale).rows.get(row)?.reset?;
        let name = &self.rows.get(row)?.reset.as_ref()?.name;
        Some(Tip::new(anchor, format!("Reset to {name}"), None))
    }

    fn options(&self) -> &[(String, Setting)] {
        match self.list.and_then(|list| self.rows.get(list.row)).map(|row| &row.control) {
            Some(Control::Choice { options, .. }) => options,
            _ => &[],
        }
    }

    pub fn layout(&self, area: Rect, scale: f32) -> Layout {
        let s = |v: f32| (v * scale).round();
        let width = (area.w - 2.0 * s(MARGIN)).clamp(0.0, s(MAX_WIDTH));
        let x = (area.x + (area.w - width) / 2.0).round();
        let start = area.y + s(MARGIN) - self.scroll;
        let right = x + width;

        let mut title = Rect::new(x, start, width, s(TITLE_HEIGHT));
        // From right to left, narrower if they do not fit.
        let docs = self.catalog.docs.then_some(DOCS_WIDTH);
        let reset = self.resets().next().map(|_| RESET_ALL_WIDTH);
        let total: f32 = [Some(FILE_BUTTON_WIDTH), docs, reset]
            .into_iter()
            .flatten()
            .map(|w| s(w) + s(CARD_GAP))
            .sum();
        let mut top = start;
        if s(TITLE_WIDTH) + total > width {
            top += title.h;
            title.h += s(CONTROL_HEIGHT);
        }
        let fit = (width / total).min(1.0);
        let mut end = right;
        let mut place = |w: f32| {
            let w = (s(w) * fit).floor();
            let rect = Rect::new(end - w, top, w, s(CONTROL_HEIGHT));
            end = rect.x - (s(CARD_GAP) * fit).floor();
            rect
        };
        let file_button = place(FILE_BUTTON_WIDTH);
        let docs_button = docs.map(&mut place);
        let reset_all = reset.map(&mut place);

        let mut y = start + title.h;
        let mut rows = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let heading = row.heading.map(|_| {
                let rect = Rect::new(x, y, width, s(HEADING_HEIGHT));
                y += rect.h;
                rect
            });
            let mut rects = RowRects { heading, ..RowRects::default() };
            let side = s(CONTROL_HEIGHT);
            // Left of the control; for the themes, right of their label.
            let reset_at = |end: f32, height: f32| {
                let top = y + ((s(height) - side) / 2.0).round();
                row.reset.as_ref().map(|_| Rect::new(end - side, top, side, side))
            };
            if let Control::Cards { cards, .. } = &row.control {
                let (w, h, gap) = (s(CARD_WIDTH), s(CARD_HEIGHT), s(CARD_GAP));
                let columns = (((width + gap) / (w + gap)).floor() as usize).max(1);
                let at = |i: usize| {
                    let (column, line) = ((i % columns) as f32, (i / columns) as f32);
                    Rect::new(x + column * (w + gap), y + s(CARDS_TOP) + line * (h + gap), w, h)
                };
                let count = cards.len() + 1;
                rects.cards = (0..count).map(at).collect();
                let lines = count.div_ceil(columns) as f32;
                rects.row = Rect::new(x, y, width, s(CARDS_TOP) + lines * (h + gap) + s(6.0));
                rects.reset = reset_at(right, CARDS_TOP);
            } else {
                rects.row = Rect::new(x, y, width, s(ROW_HEIGHT));
                let (w, h) = match row.control {
                    Control::Stepper { .. } => (STEPPER_WIDTH, CONTROL_HEIGHT),
                    Control::Switch { .. } => (SWITCH_WIDTH, SWITCH_HEIGHT),
                    _ => (CONTROL_WIDTH, CONTROL_HEIGHT),
                };
                let (w, h) = (s(w).min((width / 2.0).round()), s(h));
                let top = y + ((s(ROW_HEIGHT) - h) / 2.0).round();
                rects.control = Rect::new(right - w, top, w, h);
                rects.reset = reset_at(right - w - s(RESET_GAP), ROW_HEIGHT);
            }
            y += rects.row.h;
            rows.push(rects);
        }
        let total = y + s(MARGIN) - (area.y - self.scroll);

        let list = self.list.and_then(|list| {
            let button = rows.get(list.row)?.control;
            Some(place_list(button, self.options().len(), area, scale))
        });
        Layout { title, file_button, docs_button, reset_all, rows, total, list }
    }

    /// Where option `index` of the open list is, if it is in view.
    fn option_rect(&self, layout: &Layout, index: usize, scale: f32) -> Option<Rect> {
        let s = |v: f32| (v * scale).round();
        let (rect, shown) = layout.list?;
        let line = index.checked_sub(self.list?.first).filter(|line| *line < shown)?;
        let y = rect.y + s(LIST_PAD) + line as f32 * s(OPTION_HEIGHT);
        Some(Rect::new(rect.x + s(LIST_PAD), y, rect.w - 2.0 * s(LIST_PAD), s(OPTION_HEIGHT)))
    }

    /// What is at `(x, y)`. An open list is the only thing that takes clicks.
    pub fn hit(&self, area: Rect, scale: f32, x: f32, y: f32) -> Option<Hit> {
        if !area.contains(x, y) {
            return None;
        }
        let layout = self.layout(area, scale);
        if let Some((list, _)) = layout.list {
            if !list.contains(x, y) {
                return None;
            }
            return (0..self.options().len())
                .find(|&i| {
                    self.option_rect(&layout, i, scale).is_some_and(|rect| rect.contains(x, y))
                })
                .map(Hit::Option)
                .or(Some(Hit::List));
        }
        if layout.file_button.contains(x, y) {
            return Some(Hit::OpenFile);
        }
        if layout.docs_button.is_some_and(|rect| rect.contains(x, y)) {
            return Some(Hit::OpenDocs);
        }
        if layout.reset_all.is_some_and(|rect| rect.contains(x, y)) {
            return Some(Hit::ResetAll);
        }
        self.rows.iter().zip(&layout.rows).enumerate().find_map(|(i, (row, rects))| {
            if let Some(at) = rects.cards.iter().position(|card| card.contains(x, y))
                && let Control::Cards { cards, .. } = &row.control
            {
                return Some(match cards.get(at) {
                    None => Hit::NewCard(i),
                    Some((name, _))
                        if is_own(name) && pencil_rect(rects.cards[at], scale).contains(x, y) =>
                    {
                        Hit::EditCard(i, at)
                    }
                    Some(_) => Hit::Card(i, at),
                });
            }
            if rects.reset.is_some_and(|rect| rect.contains(x, y)) {
                return Some(Hit::Reset(i));
            }
            if !rects.control.contains(x, y) {
                return None;
            }
            match row.control {
                Control::Stepper { .. } => {
                    let side = rects.control.h;
                    if x < rects.control.x + side {
                        Some(Hit::Less(i))
                    } else {
                        (x >= rects.control.x + rects.control.w - side).then_some(Hit::More(i))
                    }
                }
                _ => Some(Hit::Control(i)),
            }
        })
    }

    /// The pointer moved. Returns whether the look changed.
    pub fn set_hover(&mut self, hover: Option<Hit>) -> bool {
        if let (Some(Hit::Option(index)), Some(list)) = (hover, &mut self.list) {
            list.marked = index;
        }
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    /// The left button went down at `(x, y)`, inside the page.
    pub fn press(&mut self, area: Rect, scale: f32, x: f32, y: f32) {
        self.focus = None;
        let hit = self.hit(area, scale, x, y);
        if hit.is_none() && self.list.take().is_some() {
            // Only closes the list.
            self.hover = None;
        }
        self.pressed = hit;
    }

    /// The left button was let go: what is under it acts if it was pressed.
    pub fn release(&mut self, area: Rect, scale: f32, x: f32, y: f32) -> Option<Outcome> {
        let pressed = self.pressed.take()?;
        if self.hit(area, scale, x, y) != Some(pressed) {
            return None;
        }
        match pressed {
            Hit::OpenFile => Some(Outcome::OpenFile),
            Hit::OpenDocs => Some(Outcome::OpenDocs),
            Hit::ResetAll => Some(Outcome::ResetAll),
            Hit::Reset(row) => self.reset(row),
            Hit::Card(row, card) => self.pick_card(row, card),
            Hit::EditCard(row, card) => self.edit_card(row, card),
            Hit::NewCard(_) => Some(Outcome::CreateTheme),
            Hit::Less(row) => self.step(row, false),
            Hit::More(row) => self.step(row, true),
            Hit::Control(row) => self.use_control(row),
            Hit::Option(index) => self.pick_option(index),
            Hit::List => None,
        }
    }

    fn pick_card(&self, row: usize, card: usize) -> Option<Outcome> {
        let Control::Cards { cards, selected } = &self.rows.get(row)?.control else { return None };
        let (name, _) = cards.get(card).filter(|_| *selected != Some(card))?;
        Some(Outcome::Change(Setting::Theme(name.clone())))
    }

    fn edit_card(&self, row: usize, card: usize) -> Option<Outcome> {
        let Control::Cards { cards, .. } = &self.rows.get(row)?.control else { return None };
        cards.get(card).map(|(name, _)| Outcome::EditTheme(name.clone()))
    }

    fn step(&self, row: usize, up: bool) -> Option<Outcome> {
        let Control::Stepper { less, more, .. } = &self.rows.get(row)?.control else { return None };
        if up { more.clone() } else { less.clone() }.map(Outcome::Change)
    }

    /// Opens a list, flips a switch, or edits the theme in use: a copy of it,
    /// when it is not the user's.
    fn use_control(&mut self, row: usize) -> Option<Outcome> {
        match &self.rows.get(row)?.control {
            Control::Choice { options, selected } => {
                let last = options.len().saturating_sub(LIST_ROWS);
                let first = selected.saturating_sub(LIST_ROWS / 2).min(last);
                self.list = Some(List { row, first, marked: *selected });
                None
            }
            Control::Switch { toggled, .. } => Some(Outcome::Change(toggled.clone())),
            Control::Cards { cards, selected } => {
                let own = selected.and_then(|card| cards.get(card)).filter(|(n, _)| is_own(n));
                Some(own.map_or(Outcome::CreateTheme, |(name, _)| Outcome::EditTheme(name.clone())))
            }
            Control::Stepper { .. } => None,
        }
    }

    fn pick_option(&mut self, index: usize) -> Option<Outcome> {
        let list = self.list?;
        let picked = match &self.rows.get(list.row)?.control {
            Control::Choice { options, selected } if *selected != index => {
                options.get(index).map(|(_, setting)| Outcome::Change(setting.clone()))
            }
            _ => None,
        };
        self.list = None;
        self.hover = None;
        picked
    }

    /// Up and Down go from one setting to the next, Left and Right change
    /// it, Enter uses it, Delete resets it and Escape closes the open list.
    pub fn key(
        &mut self,
        key: &Key,
        mods: ModifiersState,
        area: Rect,
        scale: f32,
    ) -> Option<Outcome> {
        let Key::Named(named) = key else { return None };
        if self.list.is_some() {
            return self.list_key(*named, area, scale);
        }
        let back = *named == NamedKey::ArrowUp || mods.shift_key();
        match named {
            NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::Tab => {
                let last = self.rows.len().checked_sub(1)?;
                self.focus = Some(match self.focus {
                    None if back => last,
                    None => 0,
                    Some(row) if back => row.saturating_sub(1),
                    Some(row) => (row + 1).min(last),
                });
                self.show_focus(area, scale);
                None
            }
            NamedKey::ArrowLeft | NamedKey::ArrowRight => {
                let right = *named == NamedKey::ArrowRight;
                let row = self.focus?;
                match &self.rows.get(row)?.control {
                    Control::Stepper { .. } => self.step(row, right),
                    Control::Cards { cards, selected } => {
                        let card = match selected {
                            None => 0,
                            Some(card) if right => (card + 1).min(cards.len().saturating_sub(1)),
                            Some(card) => card.saturating_sub(1),
                        };
                        self.pick_card(row, card)
                    }
                    Control::Switch { on, .. } if *on != right => self.use_control(row),
                    _ => None,
                }
            }
            NamedKey::Enter | NamedKey::Space => self.use_control(self.focus?),
            NamedKey::Delete | NamedKey::Backspace => self.reset(self.focus?),
            NamedKey::Escape => {
                self.focus = None;
                None
            }
            NamedKey::PageUp => self.scroll_by(-area.h * 0.8, area, scale),
            NamedKey::PageDown => self.scroll_by(area.h * 0.8, area, scale),
            NamedKey::Home => self.scroll_by(f32::MIN, area, scale),
            NamedKey::End => self.scroll_by(f32::MAX, area, scale),
            _ => None,
        }
    }

    fn list_key(&mut self, named: NamedKey, area: Rect, scale: f32) -> Option<Outcome> {
        let last = self.options().len().saturating_sub(1);
        let shown = self.layout(area, scale).list.map_or(1, |(_, shown)| shown.max(1));
        let list = self.list.as_mut()?;
        match named {
            NamedKey::ArrowUp => list.marked = list.marked.saturating_sub(1),
            NamedKey::ArrowDown => list.marked = (list.marked + 1).min(last),
            NamedKey::Home => list.marked = 0,
            NamedKey::End => list.marked = last,
            NamedKey::Enter | NamedKey::Space => {
                let marked = list.marked;
                return self.pick_option(marked);
            }
            NamedKey::Escape | NamedKey::Tab => {
                self.list = None;
                return None;
            }
            _ => {}
        }
        list.first = list.first.clamp((list.marked + 1).saturating_sub(shown), list.marked);
        None
    }

    /// The wheel moved `lines` (up is positive) with the pointer at `(x, y)`.
    pub fn wheel(&mut self, lines: i32, area: Rect, scale: f32, x: f32, y: f32) {
        let layout = self.layout(area, scale);
        if let Some((rect, shown)) = layout.list {
            let last = self.options().len().saturating_sub(shown);
            if let Some(list) = self.list.as_mut().filter(|_| rect.contains(x, y)) {
                list.first = list.first.saturating_add_signed(-lines as isize).min(last);
                self.hover = None;
            }
            return;
        }
        self.scroll_by(-lines as f32 * (LINE * scale).round(), area, scale);
        self.hover = None;
    }

    /// Always `None`: a scroll asks for nothing.
    fn scroll_by(&mut self, by: f32, area: Rect, scale: f32) -> Option<Outcome> {
        let most = (self.layout(area, scale).total - area.h).max(0.0);
        self.scroll = (self.scroll + by).clamp(0.0, most).round();
        None
    }

    /// Scrolls until the row with the keyboard is in view.
    fn show_focus(&mut self, area: Rect, scale: f32) {
        let layout = self.layout(area, scale);
        let Some(rects) = self.focus.and_then(|row| layout.rows.get(row)) else { return };
        let margin = (MARGIN * scale).round();
        let top = rects.heading.map_or(rects.row.y, |heading| heading.y) - margin;
        let bottom = rects.row.y + rects.row.h + margin;
        if top < area.y {
            self.scroll_by(top - area.y, area, scale);
        } else if bottom > area.y + area.h {
            self.scroll_by(bottom - area.y - area.h, area, scale);
        }
    }

    /// The window changed size: no empty space past the end.
    pub fn clamp_scroll(&mut self, area: Rect, scale: f32) {
        self.scroll_by(0.0, area, scale);
    }

    /// Another tab is in view: nothing stays half done.
    pub fn leave(&mut self) {
        self.list = None;
        self.hover = None;
        self.pressed = None;
        self.focus = None;
    }

    /// Draws the page. It may go past the top of `area`: the title bar goes
    /// over it.
    pub fn paint(&self, p: &mut Painter<'_>, theme: &Theme, area: Rect, scale: f32) {
        let s = |v: f32| (v * scale).round();
        let layout = self.layout(area, scale);
        let visible = |rect: Rect| rect.y < area.y + area.h && rect.y + rect.h > area.y;
        let text = |size: f32, color: Rgb| TextStyle { font: FontKind::Ui, size: s(size), color };
        let bold =
            |size: f32, color: Rgb| TextStyle { font: FontKind::UiBold, ..text(size, color) };

        let title = layout.title;
        p.text(title.x, title.y, "Settings", bold(20.0, theme.foreground));
        button(p, theme, layout.file_button, scale, self.hover == Some(Hit::OpenFile));
        let style = text(12.5, theme.foreground);
        centered_text(p, layout.file_button, "Open config.toml", style);
        if let Some(rect) = layout.docs_button {
            button(p, theme, rect, scale, self.hover == Some(Hit::OpenDocs));
            centered_text(p, rect, "Documentation", style);
        }
        if let Some(rect) = layout.reset_all {
            button(p, theme, rect, scale, self.hover == Some(Hit::ResetAll));
            centered_text(p, rect, "Reset all", style);
        }

        for (i, (row, rects)) in self.rows.iter().zip(&layout.rows).enumerate() {
            if let (Some(name), Some(rect)) = (row.heading, rects.heading.filter(|r| visible(*r))) {
                let style = bold(12.5, theme.accent);
                let y = rect.y + rect.h - p.line_height(style) - s(8.0);
                p.text(rect.x, y, name, style);
            }
            if !visible(rects.row) {
                continue;
            }
            let rect = rects.row;
            p.rect(rect.x, rect.y, rect.w, s(1.0).max(1.0), theme.border);
            let (name, help) = (text(13.5, theme.foreground), text(12.0, theme.muted));
            let (name_h, help_h) = (p.line_height(name), p.line_height(help));
            let cards = matches!(row.control, Control::Cards { .. });
            let height = if cards { s(CARDS_TOP) } else { rect.h };
            let y = rect.y + ((height - name_h - help_h - s(2.0)) / 2.0).round();
            let end = match rects.reset {
                Some(reset) => reset.x - s(8.0),
                None if cards => rect.x + rect.w,
                None => rects.control.x - s(16.0),
            };
            let room = (end - rect.x).max(0.0);
            p.text_clipped(rect.x, y, row.label, name, room);
            p.text_clipped(rect.x, y + name_h + s(2.0), row.help, help, room);

            if let Some(rect) = rects.reset {
                let hovered = self.hover == Some(Hit::Reset(i));
                if hovered {
                    p.rounded_rect(rect, s(RADIUS), theme.foreground, 0.12);
                }
                let color = if hovered { theme.foreground } else { theme.accent };
                icons::reset(p, rect, s(14.0), color);
            }

            let focused = self.focus == Some(i);
            if focused && !cards {
                let round = matches!(row.control, Control::Switch { .. });
                let radius = if round { rects.control.h / 2.0 } else { s(RADIUS) };
                ring(p, theme, rects.control, radius, scale);
            }
            self.paint_control(p, theme, i, rects, scale);
        }

        // How far down the page is.
        if layout.total > area.h {
            let height = (area.h * area.h / layout.total).max(s(24.0));
            let y = area.y + self.scroll / (layout.total - area.h) * (area.h - height);
            let bar = Rect::new(area.x + area.w - s(8.0), y.round(), s(4.0), height);
            p.rounded_rect(bar, s(2.0), theme.muted, 0.4);
        }
        self.paint_list(p, theme, &layout, scale);
    }

    fn paint_control(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        index: usize,
        rects: &RowRects,
        scale: f32,
    ) {
        let s = |v: f32| (v * scale).round();
        let style = TextStyle { font: FontKind::Ui, size: s(12.5), color: theme.foreground };
        let rect = rects.control;
        match &self.rows[index].control {
            Control::Cards { cards, selected } => {
                for (i, ((name, card), rect)) in cards.iter().zip(&rects.cards).enumerate() {
                    let picked = *selected == Some(i);
                    let on_pencil = self.hover == Some(Hit::EditCard(index, i));
                    let hovered = on_pencil || self.hover == Some(Hit::Card(index, i));
                    if picked && self.focus == Some(index) {
                        ring(p, theme, *rect, s(RADIUS), scale);
                    }
                    paint_card(p, theme, *rect, scale, name, card, picked, hovered);
                    if is_own(name) {
                        let color = if on_pencil { theme.foreground } else { theme.muted };
                        icons::pencil(p, pencil_rect(*rect, scale), s(13.0), color);
                    }
                }
                if let Some(rect) = rects.cards.get(cards.len()) {
                    let hovered = self.hover == Some(Hit::NewCard(index));
                    paint_new_card(p, theme, *rect, scale, hovered);
                }
            }
            Control::Choice { options, selected } => {
                let open = self.list.is_some_and(|list| list.row == index);
                button(p, theme, rect, scale, open || self.hover == Some(Hit::Control(index)));
                let arrow = Rect::new(rect.x + rect.w - rect.h, rect.y, rect.h, rect.h);
                icons::chevron(p, arrow, s(14.0), true, theme.muted);
                let y = rect.y + ((rect.h - p.line_height(style)) / 2.0).round();
                let x = rect.x + s(12.0);
                if let Some((label, _)) = options.get(*selected) {
                    p.text_clipped(x, y, label, style, (arrow.x - x).max(0.0));
                }
            }
            Control::Stepper { value, less, more } => {
                button(p, theme, rect, scale, false);
                centered_text(p, rect, value, style);
                let side = rect.h;
                let ends = [
                    (Rect { w: side, ..rect }, less, Hit::Less(index), false),
                    (
                        Rect::new(rect.x + rect.w - side, rect.y, side, side),
                        more,
                        Hit::More(index),
                        true,
                    ),
                ];
                for (end, setting, hit, plus) in ends {
                    if setting.is_some() && self.hover == Some(hit) {
                        let size = side - s(8.0);
                        let back = theme.foreground;
                        p.rounded_rect(end.centered(size, size), s(5.0), back, 0.12);
                    }
                    let color = if setting.is_some() {
                        theme.foreground
                    } else {
                        theme.background.mix(theme.muted, 0.4)
                    };
                    let (long, thin) = (s(10.0), s(1.3).max(1.0));
                    for (w, h) in [(long, thin), (thin, long)].into_iter().take(1 + plus as usize) {
                        let line = end.centered(w, h);
                        p.rect(line.x.round(), line.y.round(), w, h, color);
                    }
                }
            }
            Control::Switch { on, .. } => {
                let hovered = self.hover == Some(Hit::Control(index));
                let (back, knob) = if *on {
                    (theme.accent, theme.background)
                } else {
                    (theme.background.mix(theme.muted, 0.35), theme.foreground)
                };
                let back = if hovered { back.mix(theme.foreground, 0.12) } else { back };
                p.rounded_rect(rect, rect.h / 2.0, back, 1.0);
                let gap = s(3.0);
                let size = rect.h - 2.0 * gap;
                let x = if *on { rect.x + rect.w - gap - size } else { rect.x + gap };
                p.solid_rect(Rect::new(x, rect.y + gap, size, size), size / 2.0, knob);
            }
        }
    }

    fn paint_list(&self, p: &mut Painter<'_>, theme: &Theme, layout: &Layout, scale: f32) {
        let s = |v: f32| (v * scale).round();
        let (Some((rect, shown)), Some(list)) = (layout.list, self.list) else { return };
        let shade = if theme.is_light() { 0.03 } else { 0.08 };
        for i in 1..=4 {
            let grow = s(i as f32 * 2.0);
            let shadow = Rect::new(
                rect.x - grow,
                rect.y - grow + s(4.0),
                rect.w + 2.0 * grow,
                rect.h + 2.0 * grow,
            );
            p.rounded_rect(shadow, s(RADIUS) + grow, Rgb::default(), shade);
        }
        let fill = theme.background.mix(theme.surface, 0.8);
        let edge = theme.border.mix(theme.foreground, 0.15);
        icons::outline(p, rect, s(RADIUS), s(1.0).max(1.0), edge, fill);

        let options = self.options();
        let selected = match self.rows.get(list.row).map(|row| &row.control) {
            Some(Control::Choice { selected, .. }) => *selected,
            _ => return,
        };
        for (i, (label, _)) in options.iter().enumerate().skip(list.first).take(shown) {
            let Some(at) = self.option_rect(layout, i, scale) else { continue };
            if i == list.marked {
                p.rounded_rect(at, s(5.0), theme.foreground, 0.1);
            }
            let (font, color) = if i == selected {
                (FontKind::UiBold, theme.accent)
            } else {
                (FontKind::Ui, theme.foreground)
            };
            let style = TextStyle { font, size: s(12.5), color };
            let y = at.y + ((at.h - p.line_height(style)) / 2.0).round();
            p.text_clipped(at.x + s(8.0), y, label, style, (at.w - s(16.0)).max(0.0));
        }
        if options.len() > shown {
            let track = rect.h - 2.0 * s(LIST_PAD);
            let height = track * shown as f32 / options.len() as f32;
            let y = rect.y + s(LIST_PAD) + track * list.first as f32 / options.len() as f32;
            let bar = Rect::new(rect.x + rect.w - s(5.0), y.round(), s(3.0), height);
            p.rounded_rect(bar, s(1.5), theme.muted, 0.5);
        }
    }
}

/// Where the list of the control `button` goes, and how many of its
/// `options` it shows: under the button, or above when there is more room.
fn place_list(button: Rect, options: usize, area: Rect, scale: f32) -> (Rect, usize) {
    let s = |v: f32| (v * scale).round();
    let gap = s(4.0);
    let below = area.y + area.h - (button.y + button.h) - 2.0 * gap;
    let above = button.y - area.y - 2.0 * gap;
    let height = |shown: usize| shown as f32 * s(OPTION_HEIGHT) + 2.0 * s(LIST_PAD);
    let wanted = options.clamp(1, LIST_ROWS);
    let down = height(wanted) <= below || below >= above;
    let room = if down { below } else { above };
    let fit = ((room - 2.0 * s(LIST_PAD)) / s(OPTION_HEIGHT)).floor().max(1.0) as usize;
    let shown = wanted.min(fit);
    let h = height(shown);
    let y = if down { button.y + button.h + gap } else { button.y - gap - h };
    (Rect::new(button.x, y, button.w, h), shown)
}

fn button(p: &mut Painter<'_>, theme: &Theme, rect: Rect, scale: f32, lit: bool) {
    let border = scale.round().max(1.0);
    let fill = theme.background.mix(theme.foreground, if lit { 0.11 } else { 0.06 });
    let edge = theme.background.mix(theme.foreground, 0.16);
    icons::outline(p, rect, (RADIUS * scale).round(), border, edge, fill);
}

/// The ring around what the keyboard is on.
fn ring(p: &mut Painter<'_>, theme: &Theme, rect: Rect, radius: f32, scale: f32) {
    let ring = (3.0 * scale).round();
    let outer = Rect::new(rect.x - ring, rect.y - ring, rect.w + 2.0 * ring, rect.h + 2.0 * ring);
    p.rounded_rect(outer, radius + ring, theme.accent, 0.45);
}

fn centered_text(p: &mut Painter<'_>, rect: Rect, text: &str, style: TextStyle) {
    let w = p.measure(text, style).min(rect.w);
    let at = rect.centered(w, p.line_height(style));
    p.text_clipped(at.x.round(), at.y.round(), text, style, rect.w);
}

/// A theme, as a small terminal in its colors with its name below.
#[allow(clippy::too_many_arguments)]
fn paint_card(
    p: &mut Painter<'_>,
    theme: &Theme,
    rect: Rect,
    scale: f32,
    name: &str,
    card: &Theme,
    picked: bool,
    hovered: bool,
) {
    let s = |v: f32| (v * scale).round();
    let name_h = s(CARD_NAME_HEIGHT);
    let edge = if picked {
        theme.accent
    } else {
        theme.background.mix(theme.foreground, if hovered { 0.4 } else { 0.16 })
    };
    let border = s(if picked { 2.0 } else { 1.0 }).max(1.0);
    let fill = theme.background.mix(theme.foreground, 0.06);
    icons::outline(p, rect, s(RADIUS), border, edge, fill);

    // Rounded at the top only: the name goes over the bottom corners.
    let inside = Rect::new(rect.x + border, rect.y + border, rect.w - 2.0 * border, 0.0);
    let bottom = rect.y + rect.h - name_h;
    let screen = Rect { h: bottom - inside.y, ..inside };
    p.solid_rect(screen, s(RADIUS) - border, card.background);
    let below = Rect { y: screen.y + s(RADIUS), h: screen.h - s(RADIUS), ..screen };
    p.solid_rect(below, 0.0, card.background);

    let mono = TextStyle { font: FontKind::Mono, size: s(11.0), color: card.foreground };
    let (x, line) = (rect.x + s(10.0), s(17.0));
    let mut y = rect.y + s(9.0);
    let prompt = p.text(x, y, "~ ", TextStyle { color: card.muted, ..mono });
    let program = p.text(x + prompt, y, "git ", TextStyle { color: card.ansi(2), ..mono });
    p.text(x + prompt + program, y, "status", TextStyle { color: card.ansi(4), ..mono });
    y += line;
    let words = p.text(x, y, "On branch ", mono);
    p.text(x + words, y, "main", TextStyle { color: card.accent, ..mono });
    y += line + s(3.0);
    let dot = s(8.0);
    for i in 0..6 {
        let at = Rect::new(x + i as f32 * (dot + s(5.0)), y, dot, dot);
        p.rounded_rect(at, dot / 2.0, card.ansi(i + 1), 1.0);
    }

    let font = if picked { FontKind::UiBold } else { FontKind::Ui };
    let style = TextStyle { font, size: s(12.5), color: theme.foreground };
    let y = bottom + ((name_h - p.line_height(style)) / 2.0).round();
    let pencil = if is_own(name) { pencil_rect(rect, scale).w } else { s(10.0) };
    p.text_clipped(x, y, &title_case(name), style, rect.w - s(10.0) - pencil);
}

/// The card that creates a theme: a plus, and what it does below.
fn paint_new_card(p: &mut Painter<'_>, theme: &Theme, rect: Rect, scale: f32, hovered: bool) {
    let s = |v: f32| (v * scale).round();
    button(p, theme, rect, scale, hovered);
    let color = if hovered { theme.foreground } else { theme.muted };
    let above = Rect { h: rect.h - s(CARD_NAME_HEIGHT), ..rect };
    let (long, thin) = (s(18.0), s(1.5).max(1.0));
    for (w, h) in [(long, thin), (thin, long)] {
        let line = above.centered(w, h);
        p.rect(line.x.round(), (line.y + s(4.0)).round(), w, h, color);
    }
    let name = Rect { y: above.y + above.h, h: s(CARD_NAME_HEIGHT), ..rect };
    let style = TextStyle { font: FontKind::Ui, size: s(12.5), color: theme.foreground };
    centered_text(p, name, "New theme", style);
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0.0, 40.0, 1000.0, 600.0);

    fn catalog() -> Catalog {
        let shell = |name: &str, program: &str| InstalledShell {
            name: name.into(),
            command: ShellCommand::new(program, Vec::new()),
        };
        Catalog {
            themes: ["dark", "lytra"]
                .map(|name| (name.to_owned(), Theme::builtin(name).expect("built in")))
                .into(),
            fonts: vec!["Consolas".into(), "Hack".into()],
            shells: vec![
                shell("PowerShell 7", "pwsh.exe"),
                shell("Git Bash", "C:/Program Files/Git/bin/bash.exe"),
            ],
            default_shell: Some(ShellCommand::new("C:/PowerShell/7/pwsh.exe", Vec::new())),
            docs: true,
        }
    }

    fn update(page: &mut SettingsPage, config: &Config) {
        let window = Some((1200, 700));
        let font_size = config.font.size;
        page.update(&Current { config, font_size, window, folder: None });
    }

    fn page(config: &Config) -> SettingsPage {
        let mut page = SettingsPage::new(catalog());
        update(&mut page, config);
        page
    }

    fn row(page: &SettingsPage, label: &str) -> usize {
        page.rows.iter().position(|row| row.label == label).expect("a row")
    }

    fn click(page: &mut SettingsPage, rect: Rect) -> Option<Outcome> {
        let (x, y) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        page.press(AREA, 1.0, x, y);
        page.release(AREA, 1.0, x, y)
    }

    fn press_key(page: &mut SettingsPage, key: NamedKey) -> Option<Outcome> {
        page.key(&Key::Named(key), ModifiersState::empty(), AREA, 1.0)
    }

    /// The texts of a list and which one is picked.
    fn options(page: &SettingsPage, label: &str) -> (Vec<String>, usize) {
        match &page.rows[row(page, label)].control {
            Control::Choice { options, selected } => {
                (options.iter().map(|(name, _)| name.clone()).collect(), *selected)
            }
            other => panic!("not a list: {other:?}"),
        }
    }

    #[test]
    fn a_click_on_a_theme_picks_it() {
        let mut page = page(&Config::default());
        let cards = page.layout(AREA, 1.0).rows[0].cards.clone();
        let lytra = Outcome::Change(Setting::Theme("lytra".into()));
        assert_eq!(click(&mut page, cards[1]), Some(lytra));
        assert_eq!(click(&mut page, cards[0]), None, "already picked");
        // Let go somewhere else: nothing.
        page.press(AREA, 1.0, cards[1].x + 5.0, cards[1].y + 5.0);
        assert_eq!(page.release(AREA, 1.0, cards[0].x + 5.0, cards[0].y + 5.0), None);
    }

    #[test]
    fn themes_are_created_and_only_the_users_are_edited() {
        let mut config = Config::default();
        let mut page = page(&config);
        page.catalog.themes.push(("my-theme".into(), Theme::default()));
        update(&mut page, &config);
        let cards = page.layout(AREA, 1.0).rows[0].cards.clone();
        assert_eq!(cards.len(), 4, "three themes and the one to create another");
        assert_eq!(click(&mut page, cards[3]), Some(Outcome::CreateTheme));
        let edit = Outcome::EditTheme("my-theme".into());
        assert_eq!(click(&mut page, pencil_rect(cards[2], 1.0)), Some(edit.clone()));
        let picked = Outcome::Change(Setting::Theme("lytra".into()));
        assert_eq!(click(&mut page, pencil_rect(cards[1], 1.0)), Some(picked), "no pencil");

        // With the keyboard: a copy of a built-in one, or the user's own.
        press_key(&mut page, NamedKey::ArrowDown);
        assert_eq!(press_key(&mut page, NamedKey::Enter), Some(Outcome::CreateTheme));
        config.theme_name = Some("my-theme".into());
        update(&mut page, &config);
        assert_eq!(press_key(&mut page, NamedKey::Enter), Some(edit));
    }

    #[test]
    fn a_list_opens_picks_and_closes() {
        let mut page = page(&Config::default());
        let font = row(&page, "Font");
        let button = page.layout(AREA, 1.0).rows[font].control;
        assert_eq!(click(&mut page, button), None);
        let layout = page.layout(AREA, 1.0);
        let consolas = page.option_rect(&layout, 0, 1.0).expect("in view");
        let picked = Outcome::Change(Setting::FontFamily("Consolas".into()));
        assert_eq!(click(&mut page, consolas), Some(picked));
        assert!(page.list.is_none());

        // A click outside only closes it, whatever is there.
        click(&mut page, button);
        let theme = page.layout(AREA, 1.0).rows[0].cards[1];
        assert_eq!(click(&mut page, theme), None);
        assert!(page.list.is_none());
        assert!(click(&mut page, theme).is_some());
    }

    #[test]
    fn steppers_stop_at_their_limits() {
        let mut config = Config::default();
        let step = |config: &Config, up: bool| {
            let page = page(config);
            page.step(row(&page, "Mouse wheel"), up)
        };
        assert_eq!(step(&config, true), Some(Outcome::Change(Setting::WheelLines(4))));
        config.scrollback.wheel_lines = 1;
        assert_eq!(step(&config, false), None);

        // One pixel more, from the 13 of the default size.
        let page = page(&config);
        let bigger = page.step(row(&page, "Font size"), true);
        assert_eq!(bigger, Some(Outcome::Change(Setting::FontSize(10.5))));
    }

    #[test]
    fn only_what_changed_can_be_reset() {
        let mut config = Config::default();
        let untouched = page(&config);
        assert_eq!(untouched.resets().count(), 0);
        let layout = untouched.layout(AREA, 1.0);
        assert!(layout.reset_all.is_none() && layout.rows.iter().all(|row| row.reset.is_none()));

        config.window.inactive_dim = 50;
        config.theme_name = Some("lytra".into());
        config.shell.program = Some("nu.exe".into());
        let mut page = page(&config);
        let names: Vec<_> = page.resets().map(|(name, _)| name).collect();
        assert_eq!(names, ["Theme", "Darken inactive panes", "Shell"]);
        let layout = page.layout(AREA, 1.0);
        assert_eq!(click(&mut page, layout.reset_all.expect("shown")), Some(Outcome::ResetAll));

        let dim = row(&page, "Darken inactive panes");
        let arrow = layout.rows[dim].reset.expect("shown");
        assert!(arrow.x + arrow.w < layout.rows[dim].control.x);
        let back = Outcome::Change(Setting::InactiveDim(20));
        assert_eq!(click(&mut page, arrow), Some(back.clone()));
        page.set_hover(Some(Hit::Reset(dim)));
        assert_eq!(page.tip(AREA, 1.0).expect("a tip").label, "Reset to 20%");
        page.set_hover(Some(Hit::Reset(row(&page, "Shell"))));
        assert_eq!(page.tip(AREA, 1.0).expect("a tip").label, "Reset to PowerShell 7");

        page.focus = Some(dim);
        assert_eq!(press_key(&mut page, NamedKey::Delete), Some(back));
        page.focus = Some(dim + 2);
        assert_eq!(press_key(&mut page, NamedKey::Delete), None, "it is the default");
    }

    /// Every setting changed, and then reset, gives the defaults.
    #[test]
    fn resetting_everything_gives_the_defaults() {
        let text = "[theme]\npreset = \"lytra\"\n[font]\nfamily = \"Consolas\"\nsize = 12\n\
            [window]\npadding = 4\nwidth = 900\nheight = 500\nopacity = 80\ninactive_dim = 0\n\
            [scrollback]\nlines = 500\nwheel_lines = 9\n\
            [shell]\nprogram = \"nu\"\nargs = [\"-x\"]\nworking_directory = \"C:/x\"\n\
            integration = false\n[renderer]\nbackend = \"gpu\"\n";
        let dir = std::env::temp_dir().join(format!("lytra-term-reset-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("config.toml");
        std::fs::write(&path, text).expect("write");
        let page = page(&Config::load_from(&path).expect("valid"));
        assert_eq!(page.resets().count(), page.rows.len(), "every row has its arrow");
        let resets: Vec<Setting> = page.resets().map(|(_, setting)| setting.clone()).collect();
        let config = Config::change(&path, &resets).expect("valid");
        assert_eq!(config, Config { theme_name: Some("dark".into()), ..Config::default() });
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn values_of_the_file_that_are_no_option_are_added() {
        let mut config = Config::default();
        assert_eq!(options(&page(&config), "Font").0, ["Consolas", "Hack"]);
        config.font.family = "Comic Mono".into();
        config.scrollback.lines = 1234;
        let page = page(&config);
        assert_eq!(
            options(&page, "Font"),
            (["Comic Mono", "Consolas", "Hack"].map(String::from).into(), 0)
        );
        assert_eq!(options(&page, "History").0[0], "1,234");
    }

    #[test]
    fn the_shell_in_use_is_found() {
        let mut config = Config::default();
        assert_eq!(options(&page(&config), "Shell").1, 0, "the default is PowerShell 7");
        config.shell.program = Some(r"C:\Program Files\Git\bin\bash.exe".into());
        config.shell.args = vec!["--login".into()];
        let with_bash = page(&config);
        let (names, selected) = options(&with_bash, "Shell");
        assert_eq!((names.len(), names[selected].as_str()), (2, "Git Bash"));
        // Back to the default: nothing written in the file.
        let Control::Choice { options: all, .. } =
            &with_bash.rows[row(&with_bash, "Shell")].control
        else {
            panic!("not a list")
        };
        assert_eq!(all[0].1, Setting::Shell { program: None, args: Vec::new() });
        config.shell.program = Some("nu.exe".into());
        assert_eq!(options(&page(&config), "Shell").0[0], "nu");
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let mut page = page(&Config::default());
        assert_eq!(press_key(&mut page, NamedKey::Enter), None, "on nothing yet");
        press_key(&mut page, NamedKey::ArrowDown);
        let lytra = Outcome::Change(Setting::Theme("lytra".into()));
        assert_eq!(press_key(&mut page, NamedKey::ArrowRight), Some(lytra));
        press_key(&mut page, NamedKey::ArrowDown);
        press_key(&mut page, NamedKey::Enter);
        assert!(page.list.is_some());
        press_key(&mut page, NamedKey::ArrowUp);
        let consolas = Outcome::Change(Setting::FontFamily("Consolas".into()));
        assert_eq!(press_key(&mut page, NamedKey::Enter), Some(consolas));

        // Down to the last one, which comes into view.
        for _ in 0..page.rows.len() {
            press_key(&mut page, NamedKey::ArrowDown);
        }
        let last = page.layout(AREA, 1.0).rows.last().expect("rows").row;
        assert!(last.y + last.h <= AREA.y + AREA.h, "{last:?}");
    }

    #[test]
    fn scrolls_only_as_far_as_it_goes() {
        let mut page = page(&Config::default());
        page.wheel(5, AREA, 1.0, 500.0, 300.0);
        assert_eq!(page.scroll, 0.0);
        page.wheel(-1000, AREA, 1.0, 500.0, 300.0);
        let total = page.layout(AREA, 1.0).total;
        assert_eq!(page.scroll, total - AREA.h);
        assert_eq!(page.layout(AREA, 1.0).total, total, "the same wherever it is");
        let tall = Rect { h: 5000.0, ..AREA };
        page.clamp_scroll(tall, 1.0);
        assert_eq!(page.scroll, 0.0);
    }

    #[test]
    fn a_list_goes_where_it_fits() {
        let button = |y| Rect::new(100.0, y, 230.0, 32.0);
        let (below, shown) = place_list(button(100.0), 20, AREA, 1.0);
        assert_eq!((below.y, shown), (136.0, LIST_ROWS));
        let (above, _) = place_list(button(580.0), 5, AREA, 1.0);
        assert_eq!(above.y + above.h, 576.0);
        let low = Rect { h: 160.0, ..AREA };
        let (rect, shown) = place_list(button(60.0), 20, low, 1.0);
        assert!(shown < LIST_ROWS && rect.y + rect.h <= low.y + low.h, "{rect:?}");
    }

    #[test]
    fn the_documentation_opens_if_there_is_one() {
        let mut page = page(&Config::default());
        let button = page.layout(AREA, 1.0).docs_button.expect("shown");
        assert_eq!(click(&mut page, button), Some(Outcome::OpenDocs));
        page.catalog.docs = false;
        assert!(page.layout(AREA, 1.0).docs_button.is_none());
        assert_eq!(click(&mut page, button), None);
    }

    #[test]
    fn the_buttons_go_below_the_title_without_room() {
        let mut config = Config::default();
        config.window.inactive_dim = 50;
        let page = page(&config);
        for w in [250.0, 400.0, 500.0, 1000.0] {
            let layout = page.layout(Rect { w, ..AREA }, 1.0);
            let (file, docs) = (layout.file_button, layout.docs_button.expect("shown"));
            let reset = layout.reset_all.expect("shown");
            assert!(reset.x + reset.w < docs.x && docs.x + docs.w < file.x, "{w}");
            let below = reset.x < layout.title.x + TITLE_WIDTH;
            assert!(reset.x >= layout.title.x && (file.y > AREA.y + MARGIN) >= below, "{w}");
            let first = layout.rows[0].heading.expect("a heading");
            assert!(file.y + file.h <= first.y + 1.0, "{w}");
        }
    }

    #[test]
    fn fits_in_a_narrow_window() {
        let page = page(&Config::default());
        for w in [0.0, 40.0, 200.0, 400.0] {
            let layout = page.layout(Rect { w, ..AREA }, 1.0);
            for rects in &layout.rows {
                assert!(rects.control.w <= w, "{rects:?} in {w}");
            }
        }
    }

    #[test]
    fn names_and_numbers() {
        assert_eq!(
            ["7", "1,000", "100,000"],
            [7, 1_000, 100_000].map(thousands).each_ref().map(String::as_str)
        );
        assert_eq!(title_case("lytra"), "Lytra");
        assert_eq!(title_case("my-theme-2"), "My theme 2");
        let home = Path::new("home").join("me");
        assert_eq!(
            short_path(&home.join("code"), Some(&home)),
            Path::new("~").join("code").display().to_string()
        );
        assert_eq!(short_path(Path::new("other"), Some(&home)), "other");
    }
}

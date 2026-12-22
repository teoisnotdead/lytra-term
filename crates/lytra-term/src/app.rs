//! The application: owns the window, the renderer and the tabs (each a tree
//! of panes), and routes window and session events between them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use lytra_term_config::{Config, RendererBackend, Setting};
use lytra_term_terminal::{
    GridPoint, Key as TermKey, Link, Modifiers, MouseEvent, NamedKey as TermNamedKey, Session,
    SessionEvent, SessionObserver, ShellCommand, SpawnOptions, Syntax, encode_key, encode_mouse,
    encode_paste,
};
use lytra_ui_core::{CellSize, CellStyle, PixelSize, Rect, ScreenSnapshot, SessionId};
use lytra_ui_render::{BackendKind, FontKind, FontOptions, Painter, Renderer, TextStyle};
use lytra_ui_text::buffer::Pos;
use lytra_ui_text::editor::{Edit, Editor};
use lytra_ui_theme::Theme;
use lytra_ui_widgets::blink::Blink;
use lytra_ui_widgets::ime::{Caret, Preedit};
use lytra_ui_widgets::tooltip::{Rest, Tip};
use lytra_ui_widgets::{notice, window};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{CursorIcon, ResizeDirection, UserAttentionType, Window, WindowId};

use crate::attention;
use crate::blocks;
use crate::chrome::{self, Chrome, ChromeHit, ChromeState, TabView};
use crate::complete::{self, Completion};
use crate::dialog::{self, Choice, Dialog, Line};
use crate::file_search::{self, Target};
use crate::files::{self, Files, Hit as FileHit, KeyResult};
use crate::find_files::Batch;
use crate::git_branch::GitBranch;
use crate::handoff;
use crate::highlight::{self, Kind, Programs};
use crate::history::History;
use crate::input_box::{self, BoxView, View};
use crate::keymap::{self, Action, EditorKey};
use crate::layout::{Frame, Layout};
use crate::leave::leave;
use crate::menu::{Menu, MenuKind};
use crate::panes::{Axis, Divider, Geometry, PaneId, Panes};
use crate::search::{self, Search};
use crate::settings_page::{self, Outcome, SettingsPage};
use crate::sidebar::{self, Sidebar, View as SidebarView};
use crate::tabs::Tabs;
use crate::zoom;

const APP_NAME: &str = "Lytra Term";
const SETTINGS_TITLE: &str = "Settings";
const MIN_FONT_SIZE: f32 = 6.0;
const MAX_FONT_SIZE: f32 = 48.0;
/// Frames are capped at this rate; output arriving faster is coalesced.
const MAX_FPS: u64 = 60;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Width of the line between panes, in logical pixels.
const PANE_GAP: f32 = 1.0;
/// How far from a divider the pointer still grabs it, in logical pixels.
const DIVIDER_SLOP: f32 = 4.0;

/// Events posted to the UI thread from other threads.
#[derive(Debug)]
pub enum AppEvent {
    Session(SessionId, SessionEvent),
    /// The config file or a theme file was saved.
    ConfigChanged,
    /// Results of the search in the files.
    FoundInFiles(Batch),
    /// Another process asks for a tab here, in this folder if it gave one.
    OpenTab(Option<PathBuf>),
}

/// Forwards session events to the winit event loop.
struct ProxyObserver(EventLoopProxy<AppEvent>);

impl SessionObserver for ProxyObserver {
    fn on_event(&self, id: SessionId, event: SessionEvent) {
        // Fails only when the event loop is gone, i.e. while shutting down.
        let _ = self.0.send_event(AppEvent::Session(id, event));
    }
}

/// One shell in a tab, with its own input box.
#[derive(Debug)]
struct Pane {
    /// Where its shell started: its folder until the first prompt tells.
    started_in: Option<PathBuf>,
    session: Session,
    /// Title set by the shell, if any.
    title: Option<String>,
    /// Name of the shell, e.g. "PowerShell".
    shell_name: String,
    /// How it reads a command line.
    syntax: Syntax,
    /// It has an input box: its integration tells when it waits.
    boxed: bool,
    snapshot: ScreenSnapshot,
    /// Command line of the input box.
    editor: Editor,
    /// History or completions listed above the input box.
    menu: Option<Menu>,
    /// The search bar, when open.
    search: Option<Search>,
    /// How the last frame showed this pane (prompt, scrolled rows).
    view: View,
    /// The git branch its folder is on.
    branch: GitBranch,
    /// The shell has printed something; until then a loading message shows.
    ready: bool,
    /// Where the pane is in the window, below its bar.
    layout: Layout,
    /// The bar with the title and X, when the tab has several panes.
    header: Option<Rect>,
    /// A program draws on the whole screen: all the grid's rows show, and
    /// the input box shrinks to a strip.
    full_screen: bool,
    /// The program's title says it is working (Claude Code does).
    working: bool,
    /// It finished or rang while nobody was looking.
    attention: bool,
    /// The last command sent from the input box.
    command: Option<String>,
    /// The shell has ended.
    exited: bool,
}

impl Pane {
    fn title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.shell_name)
    }

    /// What still runs in the shell, if anything: with the shell's
    /// integration, a command was sent and its prompt has not come back.
    fn running(&self) -> Option<&str> {
        let busy = !self.exited && self.view.last_prompt.is_some() && self.view.prompt.is_none();
        busy.then(|| self.command.as_deref().unwrap_or("A program"))
    }

    /// Tab with no list open: completes the word at the cursor. One match
    /// goes straight in; several fill in what they share and open the list.
    fn start_completion(&mut self, completion: Completion) {
        let range = completion.range.clone();
        if let [only] = completion.items.as_slice() {
            self.editor.replace(range, &only.replacement);
            return;
        }
        let prefix = completion.common_prefix();
        if prefix.len() > range.len() {
            let prefix = prefix.to_owned();
            self.editor.replace(range.clone(), &prefix);
            let range = range.start..range.start + prefix.len();
            self.menu = Menu::completion(Completion { range, ..completion });
        } else {
            self.menu = Menu::completion(completion);
        }
    }

    /// Puts the selected entry of the list in the line.
    fn accept_menu(&mut self) {
        let Some(menu) = self.menu.take() else { return };
        let item = menu.selected_item();
        match &menu.kind {
            MenuKind::History => self.editor.set_text(&item.replacement),
            MenuKind::Completion { range } => self.editor.replace(range.clone(), &item.replacement),
        }
    }

    /// After the line changed: the open list follows what is typed.
    fn refresh_menu(
        &mut self,
        history: &History,
        complete_word: &mut impl FnMut(&Editor) -> Option<Completion>,
    ) {
        self.menu = match &self.menu {
            Some(menu) if menu.is_history() => Menu::history(history.matching(self.editor.text())),
            Some(_) => complete_word(&self.editor).and_then(Menu::completion),
            None => None,
        };
    }

    /// Searches again after the query changed, and shows the match.
    fn search_again(&mut self) {
        if let Some(search) = &mut self.search {
            search.set_matches(self.session.find(search.query.text()));
            self.show_match();
        }
    }

    /// Scrolls to the current match unless it is in view.
    fn show_match(&self) {
        let Some(found) = self.search.as_ref().and_then(Search::current) else { return };
        let visible = self.layout.visible_rows;
        // The first rows may be above the visible area (see `View::shift`).
        let top = self.session.view_top();
        let shown = top + usize::from(input_box::OVERSCAN)..top + usize::from(visible);
        if !shown.contains(&found.start.row) {
            self.session.scroll_to(found.start.row, visible / 2);
        }
    }

    fn loading_message(&self) -> Option<String> {
        (!self.ready).then(|| format!("Starting {}…", self.shell_name))
    }
}

/// The panels at the right of a tab: files to edit, and Markdown shown
/// formatted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Editor,
    Markdown,
}

impl Panel {
    const ALL: [Self; 2] = [Self::Editor, Self::Markdown];

    /// Markdown files open formatted, in their own panel.
    fn for_path(path: &Path) -> Self {
        if lytra_ui_widgets::icons::is_markdown(path) { Self::Markdown } else { Self::Editor }
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug)]
struct Tab {
    panes: Panes<Pane>,
    /// The files opened from the sidebar, at the right, by [`Panel`]; a
    /// panel with no files does not show.
    panels: [Files; 2],
}

impl Tab {
    fn new(panes: Panes<Pane>) -> Self {
        Self { panes, panels: [Files::default(), Files::markdown()] }
    }

    /// The tab shows the title of its focused pane.
    fn title(&self) -> &str {
        self.panes.focused().title()
    }

    fn panel(&self, panel: Panel) -> &Files {
        &self.panels[panel.index()]
    }

    fn panel_mut(&mut self, panel: Panel) -> &mut Files {
        &mut self.panels[panel.index()]
    }

    /// Where the panes go and where each panel goes, when it has files, in
    /// `content`: the panels take the right side, Markdown at the edge.
    fn areas(&self, content: Rect, gap: f32) -> (Rect, [Option<Rect>; 2]) {
        let shown: Vec<Panel> =
            Panel::ALL.into_iter().filter(|&p| !self.panel(p).is_empty()).collect();
        let mut areas = [None, None];
        if shown.is_empty() {
            return (content, areas);
        }
        let share = if shown.len() == 1 { files::SHARE } else { files::SHARE_BOTH };
        let total = (content.w * share).round();
        let each = ((total - gap * (shown.len() - 1) as f32) / shown.len() as f32).floor();
        let panes = Rect { w: (content.w - total - gap).max(0.0), ..content };
        let mut x = content.x + content.w - total;
        for panel in shown {
            areas[panel.index()] = Some(Rect { x, w: each, ..content });
            x += each + gap;
        }
        (panes, areas)
    }
}

/// Something about to close that may need a question first. Tabs are
/// named by a session of theirs: indices shift while the question waits.
#[derive(Debug, Clone)]
enum Closing {
    File {
        tab: SessionId,
        panel: Panel,
        path: PathBuf,
    },
    /// A whole panel of a tab.
    Panel {
        tab: SessionId,
        panel: Panel,
    },
    Pane {
        session: SessionId,
    },
    Tab {
        tab: SessionId,
    },
    Window,
}

/// What the question in the middle of the window is about.
#[derive(Debug, Clone)]
enum Question {
    /// Closing something, and at which stage.
    Close(Closing, Stage),
    /// Every setting back to its default.
    ResetSettings,
}

/// What is checked before closing; each stage may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Files with unsaved changes.
    Files,
    /// Programs still running.
    Programs,
    /// Nothing left to ask.
    Now,
}

/// Window-bound state, created once the platform gives us a window.
#[derive(Debug)]
struct Ui {
    window: Arc<Window>,
    renderer: Renderer,
    chrome: Chrome,
    /// Below the title bar: where the panes go.
    content: Rect,
    /// What surrounds the grid in each pane with an input box.
    frame: Frame,
    cell: CellSize,
    /// Space between panes.
    gap: f32,
}

#[derive(Debug, Default)]
struct Mouse {
    position: PhysicalPosition<f64>,
    selecting: bool,
    /// Fractional wheel movement not yet turned into whole lines.
    scroll_remainder: f32,
    /// Title bar element under the pointer and the one pressed.
    hover: Option<ChromeHit>,
    pressed: Option<ChromeHit>,
    last_caption_click: Option<Instant>,
    resize: Option<ResizeDirection>,
    /// Line between panes being dragged.
    dragging: Option<Divider>,
    /// The line of the sidebar is being dragged: how far right of it the
    /// pointer took it.
    sidebar_dragging: Option<f32>,
    /// Pane whose X is under the pointer, and the one pressed.
    pane_close_hover: Option<PaneId>,
    pane_close_pressed: Option<PaneId>,
    /// What of the file panel is under the pointer, and what was pressed.
    files_hover: Option<(Panel, FileHit)>,
    files_pressed: Option<(Panel, FileHit)>,
    /// A drag selects text in the file panel.
    files_selecting: bool,
    /// Last click in the file panel's text, to tell double clicks.
    files_click: Option<(Pos, Instant)>,
    /// Link of a pane under the pointer while Ctrl is held, and the one
    /// pressed.
    link_hover: Option<(PaneId, Link)>,
    link_pressed: Option<(PaneId, Link)>,
    /// Pane whose program got the press, until the button is released.
    reporting: Option<PaneId>,
    /// Last cell told to a program, to tell it only when it changes.
    reported: Option<(PaneId, GridPoint)>,
    /// What of a search bar is under the pointer.
    search_hover: Option<(PaneId, search::Hit)>,
    /// Whether it rested on a button long enough for its tooltip.
    rest: Rest,
    cursor: CursorIcon,
}

#[derive(Debug)]
struct FramePacer {
    last_frame: Instant,
    pending: bool,
}

pub struct App {
    config: Config,
    /// Why the config file could not be used, shown in the window until it
    /// is fixed.
    config_error: Option<String>,
    observer: Arc<dyn SessionObserver>,
    /// Brings results from other threads.
    proxy: EventLoopProxy<AppEvent>,
    /// Where the first tab opens, if the command line said.
    first_folder: Option<PathBuf>,
    ui: Option<Ui>,
    /// The page of these tabs is `settings`.
    tabs: Tabs<Tab>,
    settings: SettingsPage,
    next_session: u64,
    modifiers: ModifiersState,
    mouse: Mouse,
    pacer: FramePacer,
    clipboard: Option<arboard::Clipboard>,
    /// Which command names are programs, for coloring the input box, by
    /// [`Syntax`].
    programs: [Programs; 2],
    /// Commands run from the input box, shared by all tabs.
    history: History,
    /// The file explorer on the left.
    sidebar: Sidebar,
    /// Last click on a sidebar row, to tell double clicks.
    sidebar_click: Option<(usize, Instant)>,
    /// The panel that has the keyboard rather than the terminal.
    files_focused: Option<Panel>,
    /// Why the last save failed, or that a file has unsaved changes.
    files_notice: Option<(&'static str, String)>,
    /// The question in the middle of the window and what it is about.
    dialog: Option<(Question, Dialog)>,
    /// Closing ended with the window: the event loop stops when idle.
    exit_requested: bool,
    /// The focused shell waited for a command in the last frame; when it
    /// starts waiting again, a command ran and the files may have changed.
    saw_prompt: bool,
    /// Blinking of the input box cursor.
    blink: Blink,
    /// Text being composed with an input method, not typed yet.
    preedit: Option<Preedit>,
    /// Where the system was last told the text goes, for the window of the
    /// input method.
    ime_area: Option<Rect>,
    /// Input methods are on: there is somewhere to type.
    ime_allowed: bool,
    /// Whether the last frame drew the input box cursor.
    cursor_shown: bool,
    /// Whether the last frame had a tooltip.
    tip_shown: bool,
    /// The window has the keyboard focus.
    focused: bool,
    font_size: f32,
    /// Fatal error that stopped the event loop, reported from `main`.
    error: Option<anyhow::Error>,
}

impl App {
    pub fn new(
        config: Config,
        config_error: Option<String>,
        proxy: EventLoopProxy<AppEvent>,
        first_folder: Option<PathBuf>,
    ) -> Self {
        let font_size = zoom::load(config.font.size).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let syntax = syntax(&config);
        let history = History::load(shell_command(&config).as_ref(), syntax);
        Self {
            config,
            config_error,
            observer: Arc::new(ProxyObserver(proxy.clone())),
            proxy,
            first_folder,
            ui: None,
            tabs: Tabs::default(),
            settings: SettingsPage::default(),
            next_session: 1,
            modifiers: ModifiersState::empty(),
            mouse: Mouse::default(),
            pacer: FramePacer { last_frame: Instant::now(), pending: false },
            clipboard: None,
            programs: [Syntax::PowerShell, Syntax::Posix].map(Programs::new),
            history,
            sidebar: Sidebar::default(),
            sidebar_click: None,
            files_focused: None,
            files_notice: None,
            dialog: None,
            exit_requested: false,
            saw_prompt: false,
            blink: Blink::new(Instant::now()),
            preedit: None,
            ime_area: None,
            ime_allowed: false,
            cursor_shown: true,
            tip_shown: false,
            focused: true,
            font_size,
            error: None,
        }
    }

    pub fn into_result(self) -> anyhow::Result<()> {
        self.error.map_or(Ok(()), Err)
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        log::error!("{error:#}");
        self.error = Some(error);
        event_loop.exit();
    }

    fn create_ui(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let attributes = Window::default_attributes()
            .with_title(APP_NAME)
            .with_inner_size(LogicalSize::new(self.config.window.width, self.config.window.height))
            .with_min_inner_size(LogicalSize::new(400, 240))
            // We draw our own title bar with the tabs in it.
            .with_decorations(false)
            // Shown after the first frame, to avoid a white flash.
            .with_visible(false);
        let backend = match self.config.renderer.backend {
            RendererBackend::Cpu => BackendKind::Cpu,
            RendererBackend::Gpu => BackendKind::Gpu,
        };
        // Only possible from the start, so also for a solid background: it may
        // be changed later in the settings.
        let attributes = attributes.with_transparent(backend == BackendKind::Cpu);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::{
                CornerPreference, IconExtWindows, WindowAttributesExtWindows,
            };
            use winit::window::Icon;
            // The icon `build.rs` embeds in the executable, resource id 1.
            let icon = |size| {
                Icon::from_resource(1, Some(size))
                    .map_err(|err| log::warn!("no window icon: {err}"))
                    .ok()
            };
            attributes
                .with_undecorated_shadow(true)
                .with_corner_preference(CornerPreference::Round)
                .with_window_icon(icon(winit::dpi::PhysicalSize::new(16, 16)))
                .with_taskbar_icon(icon(winit::dpi::PhysicalSize::new(32, 32)))
        };
        let window =
            Arc::new(event_loop.create_window(attributes).context("could not create the window")?);

        let size = window.inner_size();
        let renderer = Renderer::new(
            Arc::clone(&window) as Arc<dyn lytra_ui_render::WindowTarget>,
            PixelSize::new(size.width, size.height),
            self.font_options(window.scale_factor()),
            backend,
        )
        .context("could not initialize graphics")?;
        let scale = window.scale_factor();
        let (chrome, content, frame) = self.compute_layout(&renderer, scale, 0);

        self.focused = window.has_focus();
        let cell = renderer.cell_size();
        let gap = (PANE_GAP * scale as f32).round().max(1.0);
        self.ui = Some(Ui { window, renderer, chrome, content, frame, cell, gap });
        let folder = self.first_folder.take();
        self.open_tab(folder).context("could not open the first tab")?;
        self.render();
        if let Some(ui) = &self.ui {
            ui.window.set_visible(true);
        }
        Ok(())
    }

    fn font_options(&self, scale: f64) -> FontOptions {
        FontOptions {
            family: self.config.font.family.clone(),
            reading: None,
            size_pt: self.font_size,
            scale: scale as f32,
        }
    }

    /// The shell new tabs run, before adding the integration script.
    fn shell_command(&self) -> Option<ShellCommand> {
        shell_command(&self.config)
    }

    /// How the focused shell reads a command line.
    fn syntax(&self) -> Syntax {
        self.focused_pane().map_or_else(|| syntax(&self.config), |pane| pane.syntax)
    }

    /// Whether new shells get an input box: it needs the shell integration
    /// to know when the shell waits.
    fn uses_input_box(&self) -> bool {
        self.config.shell.integration
            && self.shell_command().is_some_and(|shell| shell.supports_integration())
    }

    /// The title bar, the area for the panes and what each pane has around
    /// its grid.
    fn compute_layout(
        &self,
        renderer: &Renderer,
        scale: f64,
        tabs: usize,
    ) -> (Chrome, Rect, Frame) {
        let size = renderer.size();
        let chrome = Chrome::layout(size.width as f32, scale as f32, tabs);
        let padding = (self.config.window.padding * scale as f32).round();
        let cell = renderer.cell_size();
        let frame = Frame {
            padding,
            input_height: input_box::height(cell.height, scale as f32),
            overscan: input_box::OVERSCAN,
        };
        let top = chrome.height();
        // The sidebar, when open, takes the left side: see `sidebar_area`.
        let left =
            if self.sidebar.open { (self.sidebar.width() * scale as f32).round() } else { 0.0 };
        let left = left.min(size.width as f32 / 2.0);
        let content = Rect::new(
            left,
            top,
            (size.width as f32 - left).max(0.0),
            (size.height as f32 - top).max(0.0),
        );
        (chrome, content, frame)
    }

    /// Recomputes where everything goes and resizes the sessions whose grid
    /// changed.
    fn relayout(&mut self) {
        let Some(ui) = &self.ui else { return };
        let scale = ui.window.scale_factor();
        let (chrome, content, frame) = self.compute_layout(&ui.renderer, scale, self.tabs.count());
        let cell = ui.renderer.cell_size();
        let gap = (PANE_GAP * scale as f32).round().max(1.0);
        if let Some(ui) = &mut self.ui {
            ui.chrome = chrome;
            ui.content = content;
            ui.frame = frame;
            ui.cell = cell;
            ui.gap = gap;
        }
        let header_h = (chrome::PANE_HEADER_HEIGHT * scale as f32).round();
        for tab in self.tabs.iter_mut() {
            let geometry = tab.panes.geometry(tab.areas(content, gap).0, gap);
            let header_h = if tab.panes.len() > 1 { header_h } else { 0.0 };
            for (id, rect) in geometry.panes {
                let Some(pane) = tab.panes.get_mut(id) else { continue };
                pane.header = (header_h > 0.0).then_some(Rect { h: header_h, ..rect });
                let body = Rect { y: rect.y + header_h, h: (rect.h - header_h).max(0.0), ..rect };
                let frame = if pane.boxed { frame } else { frame.without_box() };
                let layout = Layout::compute(body, cell, frame);
                let layout = if pane.full_screen { layout.full_screen() } else { layout };
                if layout.grid != pane.layout.grid || layout.cell != pane.layout.cell {
                    pane.session.resize(layout.grid, cell);
                    if let Some(search) = &mut pane.search {
                        search.stale = true;
                    }
                }
                pane.layout = layout;
            }
        }
        self.request_redraw();
    }

    /// Starts a shell sized for `layout`, in `folder` or, without one, in the
    /// folder of the focused shell.
    fn spawn_pane(&mut self, layout: Layout, folder: Option<PathBuf>) -> anyhow::Result<Pane> {
        let id = SessionId(self.next_session);
        self.next_session += 1;

        let working_directory =
            folder.filter(|folder| folder.is_dir()).or_else(|| self.new_shell_folder());
        let integrate = self.config.shell.integration;
        let (syntax, boxed) = (syntax(&self.config), self.uses_input_box());
        let shell = self
            .shell_command()
            .map(|shell| if integrate { shell.with_integration() } else { shell });
        let shell_name =
            shell.as_ref().map_or_else(|| "shell".to_owned(), ShellCommand::display_name);
        let options = SpawnOptions {
            shell,
            working_directory,
            scrollback_lines: self.config.scrollback.lines,
        };
        let session =
            Session::spawn(id, &options, layout.grid, layout.cell, Arc::clone(&self.observer))?;
        Ok(Pane {
            started_in: options.working_directory,
            session,
            title: None,
            shell_name,
            syntax,
            boxed,
            snapshot: ScreenSnapshot::default(),
            editor: Editor::default(),
            menu: None,
            search: None,
            view: View::default(),
            branch: GitBranch::default(),
            ready: false,
            layout,
            header: None,
            full_screen: false,
            working: false,
            attention: false,
            command: None,
            exited: false,
        })
    }

    /// Opens a tab in `folder` or, without one, in the focused shell's.
    fn open_tab(&mut self, folder: Option<PathBuf>) -> anyhow::Result<()> {
        let Some(ui) = &self.ui else { return Ok(()) };
        let frame = if self.uses_input_box() { ui.frame } else { ui.frame.without_box() };
        let layout = Layout::compute(ui.content, ui.cell, frame);
        let pane = self.spawn_pane(layout, folder)?;
        self.tabs.open(Tab::new(Panes::new(pane)));
        self.relayout();
        self.on_active_tab_changed();
        Ok(())
    }

    /// Splits the focused pane of the active tab with a new shell.
    fn split(&mut self, axis: Axis) -> anyhow::Result<()> {
        let Some(layout) = self.focused_pane().map(|pane| pane.layout) else { return Ok(()) };
        // Started at the old size; `relayout` gives it its own right away.
        let pane = self.spawn_pane(layout, None)?;
        if let Some(tab) = self.tabs.active_mut() {
            tab.panes.split(axis, pane);
        }
        self.relayout();
        self.on_active_tab_changed();
        Ok(())
    }

    /// Closes tab `index`, after asking about unsaved files and running
    /// programs.
    fn close_tab(&mut self, index: usize) {
        if self.tabs.page_index() == Some(index) {
            self.close_settings();
            return;
        }
        if let Some(tab) = self.tab_session(index) {
            self.request_close(Closing::Tab { tab }, Stage::Files);
        }
    }

    /// Closes one pane (with the last pane of a tab, the tab), after asking
    /// like [`App::close_tab`].
    fn close_pane(&mut self, tab_index: usize, pane: PaneId) {
        let Some(pane) = self.tabs.get(tab_index).and_then(|tab| tab.panes.get(pane)) else {
            return;
        };
        let session = pane.session.id();
        self.request_close(Closing::Pane { session }, Stage::Files);
    }

    /// The close button of the window, or Alt+F4.
    fn close_window(&mut self) {
        if self.dialog.is_none() {
            self.request_close(Closing::Window, Stage::Files);
        }
    }

    /// A session of tab `index`, to name it while indices may shift.
    fn tab_session(&self, index: usize) -> Option<SessionId> {
        let tab = self.tabs.get(index)?;
        Some(tab.panes.focused().session.id())
    }

    /// The tabs whose files close with `closing`.
    fn tabs_closing(&self, closing: &Closing) -> Vec<usize> {
        let tab = |session: &SessionId| self.find_session(*session).map(|(index, _)| index);
        match closing {
            Closing::File { tab: s, .. }
            | Closing::Panel { tab: s, .. }
            | Closing::Tab { tab: s } => tab(s).into_iter().collect(),
            // A pane takes the files with it only as the last of its tab.
            Closing::Pane { session } => tab(session)
                .filter(|&index| self.tabs.get(index).is_some_and(|t| t.panes.len() == 1))
                .into_iter()
                .collect(),
            Closing::Window => (0..self.tabs.iter().count()).collect(),
        }
    }

    /// The panels whose files close with `closing`: tab index and panel.
    fn panels_closing(&self, closing: &Closing) -> Vec<(usize, Panel)> {
        let tabs = self.tabs_closing(closing);
        match closing {
            Closing::File { panel, .. } | Closing::Panel { panel, .. } => {
                tabs.into_iter().map(|tab| (tab, *panel)).collect()
            }
            _ => tabs.into_iter().flat_map(|tab| Panel::ALL.map(|p| (tab, p))).collect(),
        }
    }

    /// Names of the files with unsaved changes that `closing` would lose.
    fn unsaved_in(&self, closing: &Closing) -> Vec<String> {
        let panels = self.panels_closing(closing);
        let files =
            panels.iter().filter_map(|&(tab, panel)| Some(self.tabs.get(tab)?.panel(panel)));
        if let Closing::File { path, .. } = closing {
            return files
                .filter_map(|f| f.doc(f.index_of(path)?))
                .filter(|doc| doc.is_dirty())
                .map(|doc| doc.name().to_owned())
                .collect();
        }
        files.flat_map(Files::dirty).map(|doc| doc.name().to_owned()).collect()
    }

    /// Commands still running that `closing` would stop.
    fn running_in(&self, closing: &Closing) -> Vec<String> {
        let panes: Vec<&Pane> = match closing {
            Closing::File { .. } | Closing::Panel { .. } => Vec::new(),
            Closing::Pane { session } => self
                .find_session(*session)
                .and_then(|(index, pane)| self.tabs.get(index)?.panes.get(pane))
                .into_iter()
                .collect(),
            Closing::Tab { .. } | Closing::Window => self
                .tabs_closing(closing)
                .iter()
                .filter_map(|&index| self.tabs.get(index))
                .flat_map(|tab| tab.panes.iter().map(|(_, pane)| pane))
                .collect(),
        };
        panes.iter().filter_map(|pane| pane.running()).map(str::to_owned).collect()
    }

    /// Goes on closing from `stage`: shows the first question needed, or
    /// closes.
    fn request_close(&mut self, closing: Closing, stage: Stage) {
        self.request_redraw();
        if stage == Stage::Files {
            let names = self.unsaved_in(&closing);
            if !names.is_empty() {
                let dialog = unsaved_dialog(&names);
                self.dialog = Some((Question::Close(closing, Stage::Files), dialog));
                return;
            }
        }
        if stage != Stage::Now {
            let commands = self.running_in(&closing);
            if !commands.is_empty() {
                let dialog = running_dialog(&closing, &commands, self.tabs.count());
                self.dialog = Some((Question::Close(closing, Stage::Programs), dialog));
                return;
            }
        }
        self.close_now(closing);
    }

    /// The answer to the question in the middle of the window.
    fn on_dialog_choice(&mut self, choice: Choice) {
        let Some((question, _)) = self.dialog.take() else { return };
        self.mouse.cursor = CursorIcon::Default;
        self.request_redraw();
        let (closing, stage) = match question {
            Question::Close(closing, stage) => (closing, stage),
            Question::ResetSettings => {
                if choice == Choice::Reset {
                    self.reset_settings();
                }
                return;
            }
        };
        match (stage, choice) {
            (_, Choice::Cancel) => {}
            (Stage::Files, Choice::Save) => match self.save_unsaved(&closing) {
                Ok(()) => self.request_close(closing, Stage::Programs),
                Err(err) => self.files_notice = Some(("File not saved", err)),
            },
            (Stage::Files, _) => self.request_close(closing, Stage::Programs),
            _ => self.close_now(closing),
        }
    }

    /// Saves the files `closing` would lose.
    fn save_unsaved(&mut self, closing: &Closing) -> Result<(), String> {
        for (index, panel) in self.panels_closing(closing) {
            let Some(tab) = self.tabs.get_mut(index) else { continue };
            let files = tab.panel_mut(panel);
            if let Closing::File { path, .. } = closing {
                let Some(at) = files.index_of(path) else { continue };
                files.save_at(at).map_err(|err| format!("{}: {err}", path.display()))?;
            } else {
                files.save_dirty()?;
            }
        }
        Ok(())
    }

    /// Closes without asking.
    fn close_now(&mut self, closing: Closing) {
        match closing {
            Closing::File { tab, panel, path } => {
                let Some((index, _)) = self.find_session(tab) else { return };
                let Some(tab) = self.tabs.get_mut(index) else { return };
                let files = tab.panel_mut(panel);
                if let Some(at) = files.index_of(&path) {
                    files.close(at);
                }
                if files.is_empty() {
                    self.panel_gone(panel);
                }
            }
            Closing::Panel { tab, panel } => {
                let Some((index, _)) = self.find_session(tab) else { return };
                let Some(tab) = self.tabs.get_mut(index) else { return };
                *tab.panel_mut(panel) =
                    if panel == Panel::Markdown { Files::markdown() } else { Files::default() };
                self.panel_gone(panel);
            }
            Closing::Pane { session } => {
                let Some((index, pane)) = self.find_session(session) else { return };
                let Some(tab) = self.tabs.get_mut(index) else { return };
                if tab.panes.len() == 1 {
                    self.close_tab_now(index);
                    return;
                }
                drop(tab.panes.close(pane));
                self.mouse.dragging = None;
                self.relayout();
                if index == self.tabs.active_index() {
                    self.on_active_tab_changed();
                }
            }
            Closing::Tab { tab } => {
                if let Some((index, _)) = self.find_session(tab) {
                    self.close_tab_now(index);
                }
            }
            Closing::Window => self.exit_requested = true,
        }
        self.request_redraw();
    }

    fn close_tab_now(&mut self, index: usize) {
        // Dropping the tab shuts its sessions (and shells) down.
        drop(self.tabs.close(index));
        if self.tabs.count() == 0 {
            self.exit_requested = true;
        } else {
            self.files_focused = None;
            self.relayout();
            self.on_active_tab_changed();
        }
    }

    /// A panel closed: the keyboard goes back to the terminal and the panes
    /// take the room.
    fn panel_gone(&mut self, panel: Panel) {
        if self.files_focused == Some(panel) {
            self.files_focused = None;
        }
        self.mouse.files_hover = None;
        self.files_notice = None;
        self.relayout();
    }

    /// Where the question goes: the whole window.
    fn dialog_area(&self) -> Option<(Rect, f32)> {
        let ui = self.ui.as_ref()?;
        let size = ui.renderer.size();
        let area = Rect::new(0.0, 0.0, size.width as f32, size.height as f32);
        Some((area, ui.window.scale_factor() as f32))
    }

    fn dialog_layout(&self) -> Option<dialog::Layout> {
        let (_, dialog) = self.dialog.as_ref()?;
        let (area, scale) = self.dialog_area()?;
        Some(dialog.layout(area, scale))
    }

    fn on_active_tab_changed(&mut self) {
        self.mouse.selecting = false;
        if !self.tabs.page_in_view() {
            self.settings.leave();
        }
        self.blink.reset(Instant::now());
        self.update_window_title();
        self.request_redraw();
    }

    fn focus_pane(&mut self, id: PaneId) {
        if self.tabs.active_mut().is_some_and(|tab| tab.panes.focus(id)) {
            self.on_active_tab_changed();
        }
    }

    fn update_window_title(&self) {
        let title = if self.tabs.page_in_view() {
            Some(SETTINGS_TITLE)
        } else {
            self.tabs.active().map(Tab::title)
        };
        if let (Some(ui), Some(title)) = (&self.ui, title) {
            ui.window.set_title(&format!("{title} — {APP_NAME}"));
        }
    }

    /// Asks for a frame; frames are paced in `about_to_wait`.
    fn request_redraw(&mut self) {
        self.pacer.pending = true;
    }

    fn focused_pane(&self) -> Option<&Pane> {
        self.tabs.active().map(|tab| tab.panes.focused())
    }

    /// Where the panes of the active tab are.
    fn geometry(&self) -> Option<Geometry> {
        let ui = self.ui.as_ref()?;
        let tab = self.tabs.active()?;
        Some(tab.panes.geometry(tab.areas(ui.content, ui.gap).0, ui.gap))
    }

    /// The pane of the active tab whose X is at `(x, y)`.
    /// The tooltip of the button under the pointer.
    fn tip_under_pointer(&self) -> Option<Tip> {
        let mouse = &self.mouse;
        let dragging = mouse.dragging.is_some() || mouse.sidebar_dragging.is_some();
        if self.dialog.is_some() || dragging || mouse.resize.is_some() {
            return None;
        }
        let ui = self.ui.as_ref()?;
        let scale = ui.window.scale_factor() as f32;
        if let Some(hit) = mouse.hover {
            let (label, action) = match hit {
                ChromeHit::Tab(i) => {
                    let title = self.tabs.get(i).map_or(SETTINGS_TITLE, Tab::title);
                    (title, Some(Action::SelectTab(i)))
                }
                ChromeHit::CloseTab(i) => {
                    // The shortcut closes the focused pane: the tab, when
                    // it is its only one.
                    let same = i == self.tabs.active_index()
                        && self.tabs.get(i).is_none_or(|tab| tab.panes.len() == 1);
                    ("Close tab", same.then_some(Action::ClosePane))
                }
                ChromeHit::NewTab => ("New tab", Some(Action::NewTab)),
                ChromeHit::Sidebar if self.sidebar.open => {
                    ("Hide sidebar", Some(Action::ToggleSidebar))
                }
                ChromeHit::Sidebar => ("Show sidebar", Some(Action::ToggleSidebar)),
                ChromeHit::Settings => (SETTINGS_TITLE, Some(Action::OpenSettings)),
                ChromeHit::Minimize => ("Minimize", None),
                ChromeHit::Maximize if ui.window.is_maximized() => ("Restore", None),
                ChromeHit::Maximize => ("Maximize", None),
                ChromeHit::Close => ("Close", None),
                ChromeHit::Caption => return None,
            };
            return Some(Tip::new(ui.chrome.rect(hit)?, label, action.and_then(keymap::keys)));
        }
        if let Some(tip) = self.sidebar_area().and_then(|area| self.sidebar.tip(area, scale)) {
            return Some(tip);
        }
        if let Some((area, scale)) = self.settings_area() {
            return self.settings.tip(area, scale);
        }
        if let Some((panel, hit)) = mouse.files_hover {
            let (_, layout) = self.panel_layout(panel)?;
            return self.tabs.active()?.panel(panel).tip(&layout, hit);
        }
        let panes = &self.tabs.active()?.panes;
        if let Some((id, hit)) = mouse.search_hover {
            return search::Bar::layout(panes.get(id)?.layout.area, scale).tip(hit);
        }
        let id = mouse.pane_close_hover?;
        let rect = chrome::pane_close_rect(panes.get(id)?.header?, scale);
        let keys = keymap::keys(Action::ClosePane).filter(|_| id == panes.focused_id());
        Some(Tip::new(rect, "Close pane", keys))
    }

    /// The pointer moved: its button's tooltip is to come, or goes away.
    fn update_tip(&mut self) {
        let now = Instant::now();
        let shown = self.mouse.rest.shows(now);
        let anchor = self.tip_under_pointer().map(|tip| tip.anchor);
        self.mouse.rest.moved(anchor, now);
        if shown != self.mouse.rest.shows(now) {
            self.request_redraw();
        }
    }

    /// A click or a key hides the tooltip.
    fn dismiss_tip(&mut self) {
        if self.mouse.rest.shows(Instant::now()) {
            self.request_redraw();
        }
        self.mouse.rest.dismiss();
    }

    fn pane_close_at(&self, x: f32, y: f32) -> Option<PaneId> {
        let scale = self.ui.as_ref()?.window.scale_factor() as f32;
        self.tabs.active()?.panes.iter().find_map(|(id, pane)| {
            let header = pane.header?;
            chrome::pane_close_rect(header, scale).contains(x, y).then_some(id)
        })
    }

    /// The web address in the text of a pane under the pointer.
    fn link_under_pointer(&self) -> Option<(PaneId, Link)> {
        if self.dialog.is_some() || self.mouse.resize.is_some() {
            return None;
        }
        let (x, y) = (self.mouse.position.x as f32, self.mouse.position.y as f32);
        let id = self.geometry()?.pane_at(x, y)?;
        let pane = self.tabs.active()?.panes.get(id)?;
        // An open list may cover the text; the bar and input box are not text.
        if pane.menu.is_some() || !pane.layout.area.contains(x, y) || self.search_at(x, y).is_some()
        {
            return None;
        }
        let (col, row, _) = pane.layout.cell_at(x, y);
        let link = pane.session.link_at(GridPoint { col, row: row + pane.view.shift })?;
        crate::settings::is_web_address(&link.uri).then_some((id, link))
    }

    /// Underlines the link under the pointer while Ctrl is held: a click
    /// would open it. Returns whether there is one.
    fn update_link_hover(&mut self) -> bool {
        let active = self.modifiers.control_key() && !self.mouse.selecting;
        let link = active.then(|| self.link_under_pointer()).flatten();
        if link != self.mouse.link_hover {
            let cursor = if link.is_some() { CursorIcon::Pointer } else { CursorIcon::Default };
            if let Some(ui) = &self.ui
                && link.is_some() != self.mouse.link_hover.is_some()
            {
                ui.window.set_cursor(cursor);
                self.mouse.cursor = cursor;
            }
            self.mouse.link_hover = link;
            self.request_redraw();
        }
        self.mouse.link_hover.is_some()
    }

    /// Shows all the rows to programs that draw on the whole screen, and
    /// brings the input box back when they end.
    fn sync_full_screen(&mut self) {
        let Some(tab) = self.tabs.active_mut() else { return };
        let mut changed = false;
        for (_, pane) in tab.panes.iter_mut() {
            let full_screen = pane.session.full_screen();
            if full_screen != pane.full_screen {
                pane.full_screen = full_screen;
                pane.menu = None;
                pane.search = None;
                changed = true;
            }
        }
        if changed {
            self.relayout();
        }
    }

    /// The focused shell waits for a command: keys go to the input box.
    fn at_prompt(&self) -> bool {
        // An open list means the box has the keys, whatever the screen shows.
        self.focused_pane().is_some_and(|pane| {
            pane.layout.input.is_some() && (pane.view.prompt.is_some() || pane.menu.is_some())
        })
    }

    /// The search bar has the keyboard.
    fn search_focused(&self) -> bool {
        self.files_focused.is_none()
            && !self.sidebar.typing()
            && self.focused_pane().and_then(|p| p.search.as_ref()).is_some_and(|s| s.focused)
    }

    /// The file panel that has the keyboard, if it is in view.
    fn typing_panel(&self) -> Option<Panel> {
        self.files_focused.filter(|&panel| self.panel_layout(panel).is_some())
    }

    /// What of a pane's search bar is at `(x, y)`.
    fn search_at(&self, x: f32, y: f32) -> Option<(PaneId, search::Hit)> {
        let scale = self.ui.as_ref()?.window.scale_factor() as f32;
        self.tabs.active()?.panes.iter().find_map(|(id, pane)| {
            pane.search.as_ref()?;
            Some((id, search::Bar::layout(pane.layout.area, scale).hit(x, y)?))
        })
    }

    /// Opens the search bar of the focused pane, or goes back to it.
    fn open_search(&mut self) {
        let Some(tab) = self.tabs.active_mut() else { return };
        let pane = tab.panes.focused_mut();
        self.sidebar.search.focused = false;
        match &mut pane.search {
            Some(search) => search.focused = true,
            None => {
                let bottom = pane.session.view_top() + usize::from(pane.layout.grid.rows);
                pane.search = Some(Search::new(bottom));
            }
        }
        pane.menu = None;
        self.blink.reset(Instant::now());
        self.request_redraw();
    }

    fn on_search_hit(&mut self, hit: search::Hit) {
        let Some(tab) = self.tabs.active_mut() else { return };
        let pane = tab.panes.focused_mut();
        let Some(search) = &mut pane.search else { return };
        search.focused = true;
        match hit {
            search::Hit::Text => {}
            search::Hit::Older | search::Hit::Newer => {
                search.step(hit == search::Hit::Older);
                pane.show_match();
            }
            search::Hit::Close => pane.search = None,
        }
        self.blink.reset(Instant::now());
        self.request_redraw();
    }

    /// A key while the search bar has the keyboard: Enter goes up, to older
    /// matches, and Shift+Enter down.
    fn on_search_key(&mut self, key: EditorKey) {
        match key {
            EditorKey::Submit if self.modifiers.shift_key() => {
                self.on_search_hit(search::Hit::Newer);
            }
            EditorKey::Submit | EditorKey::Up => self.on_search_hit(search::Hit::Older),
            EditorKey::Down => self.on_search_hit(search::Hit::Newer),
            EditorKey::Edit(Edit::Clear) => self.on_search_hit(search::Hit::Close),
            EditorKey::Tab | EditorKey::BackTab => {}
            EditorKey::Insert(text) => self.edit_search(|query| query.insert(&text)),
            EditorKey::Edit(edit) => self.edit_search(|query| query.apply(edit)),
        }
    }

    fn edit_search(&mut self, edit: impl FnOnce(&mut Editor)) {
        let Some(tab) = self.tabs.active_mut() else { return };
        let pane = tab.panes.focused_mut();
        let Some(search) = &mut pane.search else { return };
        let before = search.query.text().to_owned();
        edit(&mut search.query);
        if search.query.text() != before {
            pane.search_again();
        }
        self.blink.reset(Instant::now());
        self.request_redraw();
    }

    fn on_editor_key(&mut self, key: EditorKey) {
        self.blink.reset(Instant::now());
        let Self { tabs, history, programs, .. } = self;
        let Some(tab) = tabs.active_mut() else { return };
        let pane = tab.panes.focused_mut();
        let syntax = pane.syntax;
        let programs = &mut programs[syntax as usize];
        // The shell's folder, for completing paths.
        let cwd = pane.view.prompt.as_ref().and_then(|p| complete::expand_home(&p.path));
        let mut complete_word = |editor: &Editor| {
            let (text, cursor) = (editor.text(), editor.cursor());
            complete::complete(text, cursor, cwd.as_deref(), programs.names(), syntax)
        };
        // Typing goes back to the latest output, like in every terminal.
        pane.session.scroll_to_bottom();
        match key {
            EditorKey::Insert(text) => {
                pane.editor.insert(&text);
                // A space ends the word being completed.
                if text.contains(char::is_whitespace)
                    && pane.menu.as_ref().is_some_and(|m| !m.is_history())
                {
                    pane.menu = None;
                }
                pane.refresh_menu(history, &mut complete_word);
            }
            // Escape closes the list first, then clears the line.
            EditorKey::Edit(Edit::Clear) if pane.menu.is_some() => pane.menu = None,
            // Right or End at the end of the line take the gray suggestion.
            EditorKey::Edit(Edit::Right | Edit::End)
                if pane.menu.is_none()
                    && pane.editor.at_end()
                    && let Some(full) = history.suggest(pane.editor.text()) =>
            {
                pane.editor.set_text(full);
            }
            EditorKey::Edit(edit) => {
                pane.editor.apply(edit);
                if edit.is_move() {
                    pane.menu = None;
                } else {
                    pane.refresh_menu(history, &mut complete_word);
                }
            }
            EditorKey::Up => match &mut pane.menu {
                Some(menu) => menu.up(),
                None => pane.menu = Menu::history(history.matching(pane.editor.text())),
            },
            EditorKey::Down => {
                if let Some(menu) = &mut pane.menu
                    && !menu.down()
                {
                    pane.menu = None;
                }
            }
            EditorKey::Tab => match &mut pane.menu {
                Some(menu) if !menu.is_history() => {
                    menu.down();
                }
                Some(_) => pane.accept_menu(),
                None => {
                    // Like Warp: Tab takes the gray suggestion when there is one.
                    if pane.editor.at_end()
                        && let Some(full) = history.suggest(pane.editor.text())
                    {
                        pane.editor.set_text(full);
                    } else if let Some(completion) = complete_word(&pane.editor) {
                        pane.start_completion(completion);
                    }
                }
            },
            EditorKey::BackTab => {
                if let Some(menu) = &mut pane.menu {
                    menu.up();
                }
            }
            EditorKey::Submit if pane.menu.is_some() => pane.accept_menu(),
            EditorKey::Submit => {
                let line = pane.editor.submit();
                if !line.trim().is_empty() {
                    history.push(&line);
                    // Until the next prompt shows up, keys go to the program.
                    pane.view.prompt = None;
                    pane.session.write_user_input(format!("{line}\r").into_bytes());
                }
            }
        }
        self.request_redraw();
    }

    fn active_session(&self) -> Option<&Session> {
        self.focused_pane().map(|pane| &pane.session)
    }

    fn render(&mut self) {
        self.sync_full_screen();
        // The text may have moved under a still pointer.
        self.update_link_hover();
        let searching = self.search_focused();
        let typing_panel = self.typing_panel();
        let now = Instant::now();
        self.tip_shown = self.mouse.rest.shows(now);
        // Not when its button moved away from under the pointer.
        let tip = self.tip_under_pointer().filter(|tip| self.mouse.rest.shows_on(tip.anchor, now));
        self.update_settings();
        let settings = self.tabs.page_in_view().then_some(&self.settings);
        let Some(ui) = &mut self.ui else { return };
        let started = Instant::now();
        self.pacer.last_frame = started;
        self.pacer.pending = false;

        let theme = &self.config.theme;
        let chrome = &ui.chrome;
        let state = ChromeState {
            hover: self.mouse.hover,
            maximized: ui.window.is_maximized(),
            sidebar_open: self.sidebar.open,
        };
        let scale = ui.window.scale_factor() as f32;
        // Take a snapshot of every pane of the active tab.
        if let Some(tab) = self.tabs.active_mut() {
            for (id, pane) in tab.panes.iter_mut() {
                pane.attention &= !self.focused;
                pane.session.snapshot(theme, &mut pane.snapshot);
                if let Some((_, link)) = self.mouse.link_hover.as_ref().filter(|(on, _)| *on == id)
                {
                    for at in &link.cells {
                        if let Some(cell) = pane.snapshot.get_mut(at.col, at.row) {
                            cell.style |= CellStyle::UNDERLINE;
                        }
                    }
                }
                // Checked before the prompt is moved into the input box.
                pane.ready |= !pane.snapshot.is_blank();
                blocks::annotate(&mut pane.snapshot, theme);
                if pane.layout.input.is_some() {
                    let last = pane.view.last_prompt.take();
                    pane.view =
                        input_box::prepare(&mut pane.snapshot, pane.layout.visible_rows, last);
                    // Up in the history the prompt is out of sight, but the
                    // shell still waits at it.
                    if pane.view.prompt.is_none() && pane.session.prompt_below() {
                        pane.view.prompt = pane.view.last_prompt.clone();
                    }
                    let waiting = pane.view.prompt.is_some();
                    let shown = pane.view.prompt.as_ref().or(pane.view.last_prompt.as_ref());
                    pane.branch.update(shown, waiting, started);
                }
                if let Some(search) = &mut pane.search {
                    if search.stale {
                        search.refresh(pane.session.find(search.query.text()));
                    }
                    search.highlight(&mut pane.snapshot, pane.session.view_top(), theme);
                }
            }
        }
        // Blinks only in the focused window; otherwise it stays on.
        let cursor_visible = !self.focused || self.blink.visible(Instant::now());
        self.cursor_shown = cursor_visible;

        let search_hover = self.mouse.search_hover;
        let programs = &mut self.programs;
        let history = &self.history;
        let preedit = self.preedit.as_ref();
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        if let Some(tab) = self.tabs.active() {
            let focused = tab.panes.focused_id();
            for (id, pane) in tab.panes.iter() {
                let is_focused = id == focused;
                let spans = highlight::spans(pane.editor.text(), |name| {
                    programs[pane.syntax as usize].exists(name)
                });
                // Gray rest of the latest matching command, after the cursor.
                let suggests = is_focused && pane.menu.is_none() && preedit.is_none();
                let suggestion = (suggests && pane.editor.at_end())
                    .then(|| {
                        let typed = pane.editor.text();
                        history.suggest(typed).map(|full| full[typed.len()..].to_owned())
                    })
                    .flatten();
                panes.push(PaneFrame {
                    pane,
                    focused: is_focused,
                    spans,
                    suggestion,
                    loading: pane.loading_message(),
                    cursor_visible: is_focused
                        && cursor_visible
                        && self.files_focused.is_none()
                        && !self.sidebar.typing()
                        && !searching,
                    search_cursor: is_focused && cursor_visible && searching,
                    search_hover: search_hover.filter(|(on, _)| *on == id).map(|(_, hit)| hit),
                    close_hovered: self.mouse.pane_close_hover == Some(id),
                });
            }
            // The focused pane goes last, so its list floats over the others.
            panes.sort_by_key(|frame| frame.focused);
            if tab.panes.len() > 1 {
                dividers = tab.panes.geometry(tab.areas(ui.content, ui.gap).0, ui.gap).dividers;
            }
        }
        // The background laid over the panes without the focus.
        let dim = f32::from(self.config.window.inactive_dim.min(100)) / 100.0;

        let active = self.tabs.active_index();
        let page = self.tabs.page_index().map(|index| TabView {
            title: SETTINGS_TITLE,
            active: index == active,
            settings: true,
            attention: false,
        });
        let views: Vec<TabView<'_>> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| TabView {
                title: tab.title(),
                active: i == active,
                settings: false,
                attention: tab.panes.iter().any(|(_, pane)| pane.attention),
            })
            .chain(page)
            .collect();

        let config_error = self.config_error.as_deref();
        let content = ui.content;
        let sidebar = &self.sidebar;
        let sidebar_area = (sidebar.open && content.x > 0.0)
            .then(|| Rect::new(0.0, content.y, content.x, content.h));
        // The panels of the active tab, in the terminal font.
        let panels: Vec<(Panel, &Files, Rect, files::Layout)> = self
            .tabs
            .active()
            .map(|tab| {
                let areas = tab.areas(content, ui.gap).1;
                Panel::ALL
                    .into_iter()
                    .filter_map(|panel| {
                        let area = areas[panel.index()]?;
                        let files = tab.panel(panel);
                        Some((panel, files, area, files.layout(area, scale, ui.cell)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mono = TextStyle {
            font: FontKind::Mono,
            size: self.font_size * scale * 96.0 / 72.0,
            color: theme.foreground,
        };
        let ui_gap = ui.gap;
        let files_focused = self.files_focused;
        let files_hover = self.mouse.files_hover;
        let files_notice = self.files_notice.as_ref();
        let tip = tip.as_ref();
        let dialog = self.dialog.as_ref();
        let size = ui.renderer.size();
        let window_area = Rect::new(0.0, 0.0, size.width as f32, size.height as f32);
        let mut ime_area = None;
        let opacity = f32::from(self.config.window.opacity) / 100.0;
        ui.renderer.render(theme.background, opacity, |p: &mut Painter<'_>| {
            if let Some(settings) = settings {
                settings.paint(p, theme, content, scale);
                // It may be scrolled under the title bar.
                p.rect(0.0, 0.0, window_area.w, chrome.height(), theme.background);
            }
            chrome.paint(p, theme, &views, state);
            // The cursor of whatever has the keyboard.
            let mut caret = None;
            if let Some(area) = sidebar_area {
                let search = sidebar.paint(p, theme, area, scale, cursor_visible);
                caret = search.filter(|_| typing_panel.is_none() && sidebar.typing());
            }
            for (panel, files, area, layout) in &panels {
                // The line between the panes and the panel.
                p.rect(area.x - ui_gap, area.y, ui_gap, area.h, theme.border);
                let hover = files_hover.filter(|(on, _)| on == panel).map(|(_, hit)| hit);
                let text = files.paint(
                    p,
                    theme,
                    layout,
                    scale,
                    mono,
                    files_focused == Some(*panel),
                    cursor_visible,
                    hover,
                );
                if typing_panel == Some(*panel) {
                    caret = text;
                }
            }
            for frame in &panes {
                if frame.focused {
                    for divider in &dividers {
                        let r = divider.rect;
                        p.rect(r.x, r.y, r.w, r.h, theme.border);
                    }
                }
                let text = paint_pane(p, theme, frame, scale, mono);
                if frame.focused && typing_panel.is_none() && !sidebar.typing() {
                    caret = text;
                }
                if dim > 0.0 && !frame.focused {
                    p.rounded_rect(frame.pane.layout.pane, 0.0, theme.background, dim);
                }
            }
            if let Some(caret) = caret {
                ime_area = Some(match preedit {
                    Some(preedit) => caret.paint(p, theme, preedit, scale),
                    None => caret.area(),
                });
            }
            // At the bottom of the settings: their button to open the file, which
            // may be what the notice calls for, is at the top.
            let notice_area = match settings {
                Some(_) => Rect { y: content.y + content.h - (60.0 * scale).round(), ..content },
                None => content,
            };
            if let Some(error) = config_error {
                notice::paint(p, theme, notice_area, scale, "Settings not applied", error);
            } else if let Some((title, detail)) = files_notice {
                notice::paint(p, theme, notice_area, scale, title, detail);
            }
            if let Some(tip) = tip {
                tip.paint(p, theme, window_area, scale);
            }
            if let Some((_, dialog)) = dialog {
                dialog.paint(p, theme, window_area, scale);
            }
        });
        log::debug!("frame in {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
        // A question and the settings take keys, not text.
        let allowed = self.dialog.is_none() && (settings.is_none() || sidebar.typing());
        if allowed != self.ime_allowed {
            self.ime_allowed = allowed;
            self.ime_area = None;
            ui.window.set_ime_allowed(allowed);
        }
        if let Some(area) = ime_area
            && allowed
            && self.focused
            && self.ime_area != ime_area
        {
            self.ime_area = ime_area;
            let position = PhysicalPosition::new(area.x, area.y);
            ui.window.set_ime_cursor_area(position, PhysicalSize::new(area.w, area.h));
        }
        // After the frame: the views now say where each shell is.
        if self.sync_after_frame() {
            self.request_redraw();
        }
    }

    /// The tab and pane that run session `id`.
    fn find_session(&self, id: SessionId) -> Option<(usize, PaneId)> {
        self.tabs.iter().enumerate().find_map(|(index, tab)| {
            tab.panes
                .iter()
                .find(|(_, pane)| pane.session.id() == id)
                .map(|(pane, _)| (index, pane))
        })
    }

    fn handle_session_event(&mut self, id: SessionId, event: SessionEvent) {
        let Some((index, pane_id)) = self.find_session(id) else { return };
        let is_active = index == self.tabs.active_index();
        if event == SessionEvent::Wakeup
            && let Some(pane) = self.tabs.get_mut(index).and_then(|tab| tab.panes.get_mut(pane_id))
            && let Some(search) = &mut pane.search
        {
            search.stale = true;
        }
        let pane = || self.tabs.get(index).and_then(|tab| tab.panes.get(pane_id));

        match event {
            SessionEvent::Wakeup if is_active => self.request_redraw(),
            SessionEvent::Wakeup => {}
            SessionEvent::Bell => self.call_attention(index, pane_id),
            SessionEvent::Title(title) => self.set_pane_title(index, pane_id, Some(title)),
            SessionEvent::ResetTitle => self.set_pane_title(index, pane_id, None),
            SessionEvent::PtyWrite(text) => {
                if let Some(pane) = pane() {
                    pane.session.write(text.into_bytes());
                }
            }
            SessionEvent::ClipboardStore(text) => self.set_clipboard(text),
            SessionEvent::Exited => {
                if let Some(pane) = self.tabs.get_mut(index).and_then(|t| t.panes.get_mut(pane_id))
                {
                    pane.exited = true;
                }
                self.close_pane(index, pane_id);
            }
        }
    }

    /// A program finished or wants an answer: unless it is in view, marks
    /// its tab, and the taskbar when the window is in the background.
    fn call_attention(&mut self, index: usize, pane: PaneId) {
        if self.focused && index == self.tabs.active_index() {
            return;
        }
        if let Some(pane) = self.tabs.get_mut(index).and_then(|tab| tab.panes.get_mut(pane)) {
            pane.attention = true;
        }
        if !self.focused
            && let Some(ui) = &self.ui
        {
            ui.window.request_user_attention(Some(UserAttentionType::Informational));
        }
        self.request_redraw();
    }

    fn set_pane_title(&mut self, index: usize, pane_id: PaneId, title: Option<String>) {
        let Some(pane) = self.tabs.get_mut(index).and_then(|tab| tab.panes.get_mut(pane_id)) else {
            return;
        };
        let was_working = pane.working;
        pane.working = title.as_deref().is_some_and(attention::says_working);
        // Ended, or stopped to ask. With no title left, the program quit.
        let stopped = was_working && !pane.working && title.is_some();
        // PowerShell and cmd set the title to their own executable path,
        // which says less than the shell name we already show.
        pane.title = title.filter(|t| {
            let t = t.trim();
            !t.is_empty() && !t.to_ascii_lowercase().ends_with(".exe")
        });
        if stopped {
            self.call_attention(index, pane_id);
        }
        if index == self.tabs.active_index() {
            self.update_window_title();
        }
        self.request_redraw();
    }

    /// A tab asked for from outside (Explorer's menu): opens it and brings
    /// the window to the front.
    fn open_tab_from_outside(&mut self, folder: Option<PathBuf>) {
        if let Err(err) = self.open_tab(folder) {
            log::error!("could not open a new tab: {err:#}");
        }
        if let Some(ui) = &self.ui {
            ui.window.set_minimized(false);
            ui.window.focus_window();
        }
    }

    fn select_tab(&mut self, index: usize) {
        if self.tabs.select(index) {
            self.on_active_tab_changed();
        }
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::NewTab => {
                if let Err(err) = self.open_tab(None) {
                    log::error!("could not open a new tab: {err:#}");
                }
            }
            Action::ClosePane => {
                if let Some(tab) = self.tabs.active() {
                    let pane = tab.panes.focused_id();
                    self.close_pane(self.tabs.active_index(), pane);
                } else if self.tabs.page_in_view() {
                    self.close_settings();
                }
            }
            Action::SplitRight | Action::SplitDown => {
                let axis = if action == Action::SplitRight { Axis::Row } else { Axis::Column };
                if let Err(err) = self.split(axis) {
                    log::error!("could not split the pane: {err:#}");
                }
            }
            Action::FocusPane(direction) => {
                if let Some(tab) = self.tabs.active()
                    && let Some(geometry) = self.geometry()
                    && let Some(next) = geometry.neighbor(tab.panes.focused_id(), direction)
                {
                    self.focus_pane(next);
                }
            }
            Action::NextTab => {
                self.tabs.select_next();
                self.on_active_tab_changed();
            }
            Action::PreviousTab => {
                self.tabs.select_previous();
                self.on_active_tab_changed();
            }
            Action::SelectTab(index) => self.select_tab(index),
            Action::Copy => {
                self.copy_selection();
            }
            Action::CopyOrInterrupt => {
                let copied = self.copy_selection();
                if copied {
                    // Done.
                } else if self.search_focused() || self.sidebar.typing() {
                    // Nothing to copy, and the program is not the target.
                } else if self.at_prompt() {
                    // Like Warp: Ctrl+C at the prompt clears the line.
                    if let Some(tab) = self.tabs.active_mut() {
                        tab.panes.focused_mut().menu = None;
                    }
                    self.on_editor_key(EditorKey::Edit(Edit::Clear));
                } else if let Some(session) = self.active_session() {
                    session.write_user_input(&b"\x03"[..]);
                }
            }
            Action::Paste => self.paste(),
            Action::ScrollPageUp | Action::ScrollPageDown => {
                if let Some(pane) = self.focused_pane() {
                    let page = i32::from(pane.layout.grid.rows.saturating_sub(1).max(1));
                    pane.session.scroll(if action == Action::ScrollPageUp { page } else { -page });
                    self.request_redraw();
                }
            }
            Action::FontBigger => self.set_font_size(self.font_size + 1.0),
            Action::FontSmaller => self.set_font_size(self.font_size - 1.0),
            Action::FontReset => self.set_font_size(self.config.font.size),
            Action::Find => self.open_search(),
            Action::FindInFiles => self.open_file_search(),
            Action::OpenSettings => self.open_settings(),
            Action::ToggleSidebar => self.toggle_sidebar(),
        }
    }

    fn set_font_size(&mut self, size: f32) {
        self.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        zoom::save(self.config.font.size, self.font_size);
        self.reload_font();
    }

    fn reload_font(&mut self) {
        let Some(ui) = &self.ui else { return };
        let options = self.font_options(ui.window.scale_factor());
        if let Some(ui) = &mut self.ui
            && let Err(err) = ui.renderer.set_font(options)
        {
            log::error!("{err}");
        }
        self.relayout();
    }

    /// Reads the config again after it was saved. A config with a mistake
    /// is not used: the current one stays and a notice says what is wrong.
    fn reload_config(&mut self) {
        let Some(path) = Config::default_path() else { return };
        match Config::load_from(&path) {
            Ok(config) => {
                self.config_error = None;
                self.apply_config(config);
            }
            Err(err) => {
                log::warn!("{err}; keeping the current settings");
                self.config_error = Some(err.summary());
            }
        }
        // A theme file may be new, have other colors or, if the one in use
        // has another name now, need to be picked again.
        if self.tabs.page_index().is_some() {
            self.settings.catalog.themes = Config::themes(&path);
        }
        self.request_redraw();
    }

    /// Switches to `new` settings. Shells already open stay as they are; a
    /// new one is for the next tabs. The renderer needs a restart.
    fn apply_config(&mut self, new: Config) {
        let old = std::mem::replace(&mut self.config, new);
        if self.config.shell.program != old.shell.program {
            // With what was run in the new shell before.
            let shell = self.shell_command();
            self.history = History::load(shell.as_ref(), syntax(&self.config));
        }
        let font = &self.config.font;
        if font.size != old.font.size {
            // A new size in the file wins over Ctrl+= / Ctrl+-.
            self.font_size = font.size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        }
        if *font != old.font {
            // Also lays everything out again.
            self.reload_font();
        } else if self.config.window.padding != old.window.padding {
            self.relayout();
        }
    }

    /// Opens the settings tab, or goes back to it.
    fn open_settings(&mut self) {
        if self.tabs.page_index().is_none() {
            self.settings = SettingsPage::new(settings_page::Catalog {
                themes: Config::default_path().map(|p| Config::themes(&p)).unwrap_or_default(),
                fonts: lytra_ui_render::mono_families(),
                shells: lytra_term_terminal::installed_shells(),
                default_shell: lytra_term_terminal::default_shell(),
                docs: crate::docs::available(),
            });
        }
        self.tabs.open_page();
        self.sidebar.search.focused = false;
        self.files_focused = None;
        self.update_settings();
        self.relayout();
        self.on_active_tab_changed();
    }

    /// Closes the settings tab; with no other left, the window too.
    fn close_settings(&mut self) {
        self.tabs.close_page();
        // Lets go of the themes and the list of fonts.
        self.settings = SettingsPage::default();
        if self.tabs.count() == 0 {
            self.exit_requested = true;
            return;
        }
        self.relayout();
        self.on_active_tab_changed();
    }

    /// Where the settings page is, when it is in view, and the scale.
    fn settings_area(&self) -> Option<(Rect, f32)> {
        let ui = self.ui.as_ref().filter(|_| self.tabs.page_in_view())?;
        Some((ui.content, ui.window.scale_factor() as f32))
    }

    /// Puts the settings in use on the page.
    fn update_settings(&mut self) {
        let Some((area, scale)) = self.settings_area() else { return };
        let window = self.ui.as_ref().filter(|ui| !ui.window.is_maximized()).map(|ui| {
            let size = ui.window.inner_size().to_logical::<u32>(ui.window.scale_factor());
            (size.width, size.height)
        });
        let folder = self.focused_folder();
        self.settings.update(&settings_page::Current {
            config: &self.config,
            font_size: self.font_size,
            window,
            folder,
        });
        self.settings.clamp_scroll(area, scale);
    }

    /// Does what a click or a key in the settings page asks for.
    fn on_settings(&mut self, outcome: Option<Outcome>) {
        match outcome {
            Some(Outcome::OpenFile) => crate::settings::open(),
            Some(Outcome::OpenDocs) => {
                if let Err(err) = crate::docs::open() {
                    log::warn!("documentation: {err}");
                    self.files_notice = Some(("Documentation not opened", err.to_string()));
                }
            }
            Some(Outcome::Change(setting)) => {
                self.change_settings(&[setting]);
            }
            Some(Outcome::ResetAll) => {
                let names: Vec<_> = self.settings.resets().map(|(name, _)| name).collect();
                self.dialog = Some((Question::ResetSettings, reset_dialog(&names)));
            }
            Some(Outcome::CreateTheme) => self.create_theme(),
            Some(Outcome::EditTheme(name)) => self.edit_theme(&name),
            None => {}
        }
        self.request_redraw();
    }

    /// Puts every setting of the page back to its default.
    fn reset_settings(&mut self) {
        let settings: Vec<_> = self.settings.resets().map(|(_, setting)| setting.clone()).collect();
        self.change_settings(&settings);
    }

    /// Makes a theme of the user's own out of the colors in use, picks it
    /// and opens its file.
    fn create_theme(&mut self) {
        let Some(path) = Config::default_path() else {
            log::warn!("this system has no config folder");
            return;
        };
        match Config::create_theme(&path, &self.config.theme) {
            Ok(name) => {
                self.settings.catalog.themes = Config::themes(&path);
                if self.change_settings(&[Setting::Theme(name.clone())]) {
                    self.edit_theme(&name);
                }
            }
            Err(err) => {
                log::warn!("{err}");
                self.files_notice = Some(("Theme not created", err.summary()));
            }
        }
    }

    /// Opens the file of the theme called `name` next to a terminal, where
    /// its colors show each time it is saved.
    fn edit_theme(&mut self, name: &str) {
        let Some(path) = Config::default_path() else { return };
        if self.tabs.last_active().is_none()
            && let Err(err) = self.open_tab(None)
        {
            log::error!("could not open a new tab: {err:#}");
            return;
        }
        self.open_file(&Config::theme_path(&path, name));
    }

    /// Writes `settings` to the config file and applies them. Returns whether
    /// it could.
    fn change_settings(&mut self, settings: &[Setting]) -> bool {
        let Some(path) = Config::default_path() else {
            log::warn!("this system has no config folder");
            return false;
        };
        let changed = Config::change(&path, settings);
        let done = changed.is_ok();
        match changed {
            Ok(config) => {
                self.config_error = None;
                self.files_notice = None;
                self.apply_config(config);
                // It wins over Ctrl+=, even when the file already had it.
                for setting in settings {
                    if let Setting::FontSize(size) = setting {
                        self.set_font_size(*size);
                    }
                }
            }
            Err(err) => {
                log::warn!("{err}");
                self.files_notice = Some(("Setting not saved", err.summary()));
            }
        }
        // The next key may come before the next frame.
        self.update_settings();
        done
    }

    /// Where the sidebar is, when it is open: left of the panes.
    fn sidebar_area(&self) -> Option<Rect> {
        let ui = self.ui.as_ref()?;
        let content = ui.content;
        (self.sidebar.open && content.x > 0.0)
            .then(|| Rect::new(0.0, content.y, content.x, content.h))
    }

    /// Where the line right of the sidebar is, when the pointer at `(x, y)`
    /// is close enough to grab it.
    fn sidebar_line_at(&self, x: f32, y: f32) -> Option<f32> {
        let area = self.sidebar_area()?;
        let slop = DIVIDER_SLOP * self.ui.as_ref()?.window.scale_factor() as f32;
        let line = area.x + area.w;
        let grabs = (x - line).abs() <= slop && (area.y..area.y + area.h).contains(&y);
        grabs.then_some(line)
    }

    fn toggle_sidebar(&mut self) {
        self.sidebar.open = !self.sidebar.open;
        self.sidebar_click = None;
        if self.sidebar.open {
            if let Some(root) = self.focused_folder() {
                self.sidebar.set_root(root);
            }
            // Files may have changed while it was closed.
            self.sidebar.refresh();
        }
        self.relayout();
    }

    /// Shows the search in the files, with the keyboard in its box.
    fn open_file_search(&mut self) {
        if !self.sidebar.open {
            self.toggle_sidebar();
        }
        self.sidebar.view = SidebarView::Search;
        self.sidebar.search.focused = true;
        self.files_focused = None;
        // The files may have changed since the last time.
        self.search_files();
        self.blink.reset(Instant::now());
        self.request_redraw();
    }

    /// Starts the search in the files of the sidebar's folder.
    fn search_files(&mut self) {
        let Some(root) = self.sidebar.root().map(Path::to_path_buf) else { return };
        let proxy = self.proxy.clone();
        self.sidebar.search.start(root, move |batch| {
            // Fails only while shutting down.
            let _ = proxy.send_event(AppEvent::FoundInFiles(batch));
        });
    }

    /// A key while the box of the search in the files has the keyboard.
    fn on_file_search_key(&mut self, key: EditorKey) {
        let scale = self.ui.as_ref().map_or(1.0, |ui| ui.window.scale_factor() as f32);
        let body = self.sidebar_area().map(|area| Sidebar::body(area, scale));
        let search = &mut self.sidebar.search;
        let before = search.query.text().to_owned();
        match key {
            EditorKey::Submit => {
                if let Some(target) = search.open_selected() {
                    self.open_target(&target);
                }
            }
            EditorKey::Up | EditorKey::Down => {
                if let Some(body) = body {
                    search.step(key == EditorKey::Down, body, scale);
                }
            }
            // Back to the terminal; the results stay.
            EditorKey::Edit(Edit::Clear) => search.focused = false,
            EditorKey::Insert(text) => search.query.insert(&text),
            EditorKey::Edit(edit) => search.query.apply(edit),
            EditorKey::Tab | EditorKey::BackTab => {}
        }
        if self.sidebar.search.query.text() != before {
            self.search_files();
        }
        self.blink.reset(Instant::now());
        self.request_redraw();
    }

    /// Opens the file of a result at its line.
    fn open_target(&mut self, target: &Target) {
        self.open_file(&target.path);
        let panel = Panel::for_path(&target.path);
        if let Some((_, layout)) = self.panel_layout(panel)
            && let Some(tab) = self.tabs.active_mut()
        {
            tab.panel_mut(panel).go_to(target.line, target.range.clone(), &layout);
        }
    }

    /// A click in the sidebar, which fills `area`.
    fn on_sidebar_press(&mut self, area: Rect, scale: f32, x: f32, y: f32) {
        match Sidebar::button_at(area, scale, x, y) {
            Some(sidebar::Button::Show(SidebarView::Search)) => self.open_file_search(),
            Some(sidebar::Button::Show(view)) => {
                self.sidebar.view = view;
                self.request_redraw();
            }
            Some(sidebar::Button::Close) => self.toggle_sidebar(),
            None if self.sidebar.view == SidebarView::Files => {
                if let Some(row) = self.sidebar.row_at(area, scale, x, y) {
                    self.on_sidebar_click(row);
                }
            }
            None => {
                let body = Sidebar::body(area, scale);
                match self.sidebar.search.hit(body, scale, x, y) {
                    Some(file_search::Hit::Query) => {
                        self.sidebar.search.focused = true;
                        self.files_focused = None;
                        self.blink.reset(Instant::now());
                    }
                    Some(button @ (file_search::Hit::Case | file_search::Hit::Regex)) => {
                        self.sidebar.search.toggle(button);
                        self.search_files();
                    }
                    Some(file_search::Hit::Row(row)) => {
                        if let Some(target) = self.sidebar.search.click(row) {
                            self.open_target(&target);
                        }
                    }
                    None => {}
                }
                self.request_redraw();
            }
        }
    }

    /// Where a new shell starts: in the folder of the focused one, or, when
    /// that is gone or is not a folder (`HKCU:\`), in the configured one.
    fn new_shell_folder(&self) -> Option<PathBuf> {
        self.focused_folder()
            .filter(|folder| folder.is_dir())
            .or_else(|| self.config.shell.working_directory.clone())
    }

    /// The folder of the focused shell (the last one, while the settings are
    /// in view): from its prompt when the shell integration reports it, else
    /// where it started.
    fn focused_folder(&self) -> Option<PathBuf> {
        let pane = self.tabs.last_active().map(|tab| tab.panes.focused());
        let from_prompt = pane.and_then(|pane| {
            let prompt = pane.view.prompt.as_ref().or(pane.view.last_prompt.as_ref())?;
            complete::expand_home(&prompt.path)
        });
        from_prompt
            .or_else(|| pane?.started_in.clone())
            .or_else(|| self.config.shell.working_directory.clone())
            .or_else(|| std::env::current_dir().ok())
    }

    /// Called after each frame, when the views say where each shell is.
    /// Keeps the sidebar on the focused shell's folder; each time a command
    /// finishes, reads the files (sidebar and viewer) again, since the
    /// command may have changed them. Returns whether to draw again.
    fn sync_after_frame(&mut self) -> bool {
        let at_prompt = self.focused_pane().is_some_and(|pane| pane.view.prompt.is_some());
        let finished = at_prompt && !self.saw_prompt;
        self.saw_prompt = at_prompt;
        let mut redraw = false;
        if finished && let Some(tab) = self.tabs.active_mut() {
            for files in &mut tab.panels {
                redraw |= files.reload_clean();
            }
        }
        if self.sidebar.open {
            let moved = self.focused_folder().is_some_and(|root| self.sidebar.set_root(root));
            if finished && !moved {
                self.sidebar.refresh();
            }
            if moved && self.sidebar.view == SidebarView::Search {
                self.search_files();
            }
            redraw |= moved || finished;
        }
        redraw
    }

    /// Where `panel` of the active tab is, and how it is laid out, when it
    /// has files.
    fn panel_layout(&self, panel: Panel) -> Option<(Rect, files::Layout)> {
        let ui = self.ui.as_ref()?;
        let tab = self.tabs.active()?;
        let area = tab.areas(ui.content, ui.gap).1[panel.index()]?;
        let scale = ui.window.scale_factor() as f32;
        Some((area, tab.panel(panel).layout(area, scale, ui.cell)))
    }

    /// The panel at `(x, y)`, if any, and its layout.
    fn panel_at(&self, x: f32, y: f32) -> Option<(Panel, files::Layout)> {
        Panel::ALL.into_iter().find_map(|panel| {
            let (area, layout) = self.panel_layout(panel)?;
            area.contains(x, y).then_some((panel, layout))
        })
    }

    /// Goes from the settings to the terminal, for what happens there.
    fn leave_settings(&mut self) {
        if self.tabs.page_in_view() {
            self.tabs.leave_page();
            self.on_active_tab_changed();
        }
    }

    /// Opens `path` in the active tab, in the editor or, for Markdown,
    /// formatted in its own panel, and gives that panel the keyboard.
    fn open_file(&mut self, path: &Path) {
        self.leave_settings();
        let panel = Panel::for_path(path);
        let Some(tab) = self.tabs.active_mut() else { return };
        let files = tab.panel_mut(panel);
        let was_empty = files.is_empty();
        files.open(path);
        self.files_focused = Some(panel);
        self.sidebar.search.focused = false;
        self.blink.reset(Instant::now());
        if was_empty {
            // The panes give it room.
            self.relayout();
        }
        self.request_redraw();
    }

    /// Closes tab `index` of `panel`; with unsaved changes, after asking.
    fn close_file(&mut self, panel: Panel, index: usize) {
        let Some(tab) = self.tab_session(self.tabs.active_index()) else { return };
        let Some(doc) = self.tabs.active().and_then(|t| t.panel(panel).doc(index)) else {
            return;
        };
        let path = doc.path().to_owned();
        self.request_close(Closing::File { tab, panel, path }, Stage::Files);
    }

    /// The X of a whole panel; with unsaved changes, after asking.
    fn close_panel(&mut self, panel: Panel) {
        let Some(tab) = self.tab_session(self.tabs.active_index()) else { return };
        self.request_close(Closing::Panel { tab, panel }, Stage::Files);
    }

    /// A key while a panel has the keyboard. Returns whether it was the
    /// panel's.
    fn on_files_key(&mut self, key: files::DocKey) -> bool {
        let Some(panel) = self.files_focused else { return false };
        let Some((_, layout)) = self.panel_layout(panel) else { return false };
        let Some(tab) = self.tabs.active_mut() else { return false };
        let files = tab.panel_mut(panel);
        self.blink.reset(Instant::now());
        match files.key(key, &layout) {
            KeyResult::Done => {}
            KeyResult::Copy(text) => self.set_clipboard(text),
            KeyResult::Paste => {
                let text = self.clipboard().and_then(|c| c.get_text().ok());
                if let (Some(text), Some(tab)) = (text, self.tabs.active_mut()) {
                    tab.panel_mut(panel).paste(&text, &layout);
                }
            }
            KeyResult::Save => match files.save() {
                Ok(name) => {
                    log::info!("saved {name}");
                    self.files_notice = None;
                }
                Err(err) => self.files_notice = Some(("File not saved", err.to_string())),
            },
            KeyResult::CloseDoc => {
                let index = files.active_index();
                self.close_file(panel, index);
            }
            KeyResult::Leave => self.files_focused = None,
        }
        self.request_redraw();
        true
    }

    /// A press of the left button in `panel` at `(x, y)`.
    fn on_files_press(&mut self, panel: Panel, layout: &files::Layout, x: f32, y: f32) {
        let shift = self.modifiers.shift_key();
        let Some(tab) = self.tabs.active_mut() else { return };
        let files = tab.panel_mut(panel);
        let hit = files.hit(layout, x, y);
        self.files_focused = Some(panel);
        self.blink.reset(Instant::now());
        self.mouse.files_pressed = Some((panel, hit));
        match hit {
            FileHit::Tab(index) => {
                files.select(index);
                self.files_notice = None;
            }
            FileHit::Text(pos) => {
                let now = Instant::now();
                let double = self
                    .mouse
                    .files_click
                    .is_some_and(|(last, at)| last == pos && now - at < DOUBLE_CLICK);
                if double {
                    files.select_word(pos);
                    self.mouse.files_click = None;
                } else {
                    files.click(pos, shift, layout);
                    self.mouse.files_click = Some((pos, now));
                    self.mouse.files_selecting = true;
                }
            }
            FileHit::CloseTab(_)
            | FileHit::ClosePanel
            | FileHit::Mode(_)
            | FileHit::Link(_)
            | FileHit::Panel => {}
        }
        self.request_redraw();
    }

    /// The left button let go: buttons and links act if still under it.
    fn on_files_release(&mut self, x: f32, y: f32) {
        self.mouse.files_selecting = false;
        let Some((panel, pressed)) = self.mouse.files_pressed.take() else { return };
        let Some((_, layout)) = self.panel_layout(panel) else { return };
        let Some(tab) = self.tabs.active_mut() else { return };
        let files = tab.panel_mut(panel);
        let hit = files.hit(&layout, x, y);
        match (pressed, hit) {
            (FileHit::CloseTab(a), FileHit::CloseTab(b)) if a == b => self.close_file(panel, a),
            (FileHit::ClosePanel, FileHit::ClosePanel) => self.close_panel(panel),
            (FileHit::Mode(a), FileHit::Mode(b)) if a == b => {
                files.set_rendered(a);
                self.request_redraw();
            }
            (FileHit::Link(a), FileHit::Link(b)) if a == b => self.follow_link(panel, a),
            _ => {}
        }
    }

    /// A click on link `index` of the formatted file in `panel`: a heading
    /// of the same file scrolls there, a web address opens in the browser,
    /// and a file next to it opens here.
    fn follow_link(&mut self, panel: Panel, index: usize) {
        let Some(tab) = self.tabs.active_mut() else { return };
        let files = tab.panel_mut(panel);
        let Some(target) = files.link(index).map(str::to_owned) else { return };
        if let Some(anchor) = target.strip_prefix('#') {
            files.scroll_to_anchor(anchor);
            self.request_redraw();
            return;
        }
        if crate::settings::is_web_address(&target) {
            crate::settings::open_url(&target);
            return;
        }
        let Some(folder) = files.active().and_then(|doc| doc.path().parent()) else { return };
        let relative = target.split('#').next().unwrap_or_default().replace("%20", " ");
        let path = folder.join(relative);
        if path.is_file() {
            self.open_file(&path);
        } else {
            self.files_notice = Some(("Link not found", target));
            self.request_redraw();
        }
    }

    /// A click on row `index` of the sidebar. A second one soon after is a
    /// double click: `cd` into a folder, or the path of a file into the
    /// command line.
    fn on_sidebar_click(&mut self, index: usize) {
        let now = Instant::now();
        let double =
            self.sidebar_click.is_some_and(|(last, at)| last == index && now - at < DOUBLE_CLICK);
        self.sidebar_click = if double { None } else { Some((index, now)) };
        let Some(row) = self.sidebar.rows().get(index).cloned() else { return };
        if !double {
            self.sidebar.click(index);
            // Like Warp: picking a file shows it.
            if !row.is_dir {
                self.open_file(&row.path);
            }
            self.request_redraw();
            return;
        }
        if row.is_dir {
            // The first click opened or closed it: undo that.
            self.sidebar.click(index);
            let path = self.sidebar_relative(&row.path);
            self.type_command(&format!("cd {}", complete::quote(&path, self.syntax())));
        } else {
            let path = self.sidebar_relative(&row.path);
            self.type_text(&format!("{} ", complete::quote(&path, self.syntax())));
        }
        self.request_redraw();
    }

    /// `path` from the sidebar's folder when it is inside it (shorter to
    /// read in a command), else as it is.
    fn sidebar_relative(&self, path: &Path) -> String {
        let relative = self.sidebar.root().and_then(|root| path.strip_prefix(root).ok());
        match relative {
            Some(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
            Some(_) => ".".to_owned(),
            None => path.display().to_string(),
        }
    }

    /// Runs `command` in the focused shell, as if typed and Enter pressed.
    /// Does nothing while a program runs in a shell with the input box.
    fn type_command(&mut self, command: &str) {
        self.leave_settings();
        if self.focused_pane().is_some_and(|pane| pane.layout.input.is_some()) {
            if !self.at_prompt() {
                return;
            }
            if let Some(tab) = self.tabs.active_mut() {
                let pane = tab.panes.focused_mut();
                pane.menu = None;
                pane.editor.set_text(command);
            }
            self.on_editor_key(EditorKey::Submit);
        } else if let Some(session) = self.active_session() {
            session.write_user_input(format!("{command}\r").into_bytes());
        }
    }

    /// Types `text` where the keyboard would: the input box or the shell.
    fn type_text(&mut self, text: &str) {
        self.leave_settings();
        if self.at_prompt() {
            self.on_editor_key(EditorKey::Insert(text.to_owned()));
        } else if let Some(session) = self.active_session() {
            session.write_user_input(encode_paste(text, session.input_mode()));
        }
    }

    fn on_ime(&mut self, event: Ime) {
        log::debug!("input method: {event:?}");
        match event {
            // It may be another one, that does not know where the text goes.
            Ime::Enabled => self.ime_area = None,
            Ime::Preedit(text, cursor) => {
                self.preedit = Preedit::new(text, cursor).filter(|_| self.dialog.is_none());
                // The cursor must be in view to compose at it.
                if self.preedit.is_some()
                    && self.typing_panel().is_none()
                    && !self.sidebar.typing()
                    && !self.search_focused()
                    && let Some(session) = self.active_session()
                {
                    session.scroll_to_bottom();
                }
            }
            Ime::Commit(text) => {
                self.preedit = None;
                self.type_composed(text);
            }
            Ime::Disabled => self.preedit = None,
        }
        self.dismiss_tip();
        self.blink.reset(Instant::now());
        self.request_redraw();
    }

    /// Text from an input method, for whatever has the keyboard.
    fn type_composed(&mut self, text: String) {
        if self.dialog.is_some() || text.is_empty() {
            return;
        }
        if self.typing_panel().is_some() {
            self.on_files_key(files::DocKey::Insert(text));
        } else if let Some(text) = self.insert_in_field(text)
            && let Some(session) = self.active_session()
            // Typed, not pasted: no bracketed paste around it.
            && let Some(bytes) =
                encode_key(TermKey::Text(&text), Modifiers::default(), session.input_mode())
        {
            session.write_user_input(bytes);
        }
    }

    /// Inserts `text` in the text field that has the keyboard: a search or
    /// the input box. Gives it back when the program in the terminal has it.
    fn insert_in_field(&mut self, text: String) -> Option<String> {
        if self.sidebar.typing() {
            self.on_file_search_key(EditorKey::Insert(text));
        } else if self.search_focused() {
            self.on_search_key(EditorKey::Insert(text));
        } else if self.at_prompt() {
            self.on_editor_key(EditorKey::Insert(text));
        } else {
            return Some(text);
        }
        None
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new()
                .map_err(|err| log::warn!("clipboard unavailable: {err}"))
                .ok();
        }
        self.clipboard.as_mut()
    }

    fn set_clipboard(&mut self, text: String) {
        if let Some(clipboard) = self.clipboard()
            && let Err(err) = clipboard.set_text(text)
        {
            log::warn!("could not copy: {err}");
        }
    }

    /// Copies the selection, if any. Returns whether something was copied.
    fn copy_selection(&mut self) -> bool {
        let Some(text) = self.active_session().and_then(Session::selection_text) else {
            return false;
        };
        self.set_clipboard(text);
        if let Some(session) = self.active_session() {
            session.clear_selection();
        }
        self.request_redraw();
        true
    }

    fn paste(&mut self) {
        let Some(text) = self.clipboard_text() else {
            self.paste_image();
            return;
        };
        if let Some(text) = self.insert_in_field(text)
            && let Some(session) = self.active_session()
        {
            session.write_user_input(encode_paste(&text, session.input_mode()));
        }
    }

    /// The text to paste; for files copied in the explorer, their paths.
    fn clipboard_text(&mut self) -> Option<String> {
        let clipboard = self.clipboard()?;
        if let Ok(text) = clipboard.get_text() {
            return Some(text);
        }
        let files = clipboard.get().file_list().ok().filter(|files| !files.is_empty())?;
        // To a program (Claude Code) they go as the system writes them.
        let for_bash = self.at_prompt() && self.syntax() == Syntax::Posix;
        let quoted = |path: &PathBuf| {
            let path = path.display().to_string();
            if for_bash {
                return complete::quote(&path, Syntax::Posix);
            }
            if path.contains(' ') { format!("\"{path}\"") } else { path }
        };
        Some(files.iter().map(quoted).collect::<Vec<_>>().join(" "))
    }

    /// An image cannot go through a terminal: Claude Code reads it from the
    /// clipboard itself when it gets Alt+V. Other programs get nothing.
    fn paste_image(&self) {
        if self.at_prompt()
            || self.search_focused()
            || self.sidebar.typing()
            || !clipboard_has_image()
        {
            return;
        }
        let Some(pane) = self.focused_pane() else { return };
        // Without the input box the command is not known.
        let claude =
            pane.command.as_ref().is_none_or(|c| c.to_ascii_lowercase().contains("claude"));
        if claude && pane.session.input_mode().bracketed_paste {
            pane.session.write_user_input(b"\x1bv".as_slice());
        }
    }

    /// Tells the program of pane `id` what the mouse did, if it asked for
    /// that. Returns whether it did.
    fn report_mouse(&mut self, id: PaneId, event: MouseEvent, x: f32, y: f32) -> bool {
        let Some(pane) = self.tabs.active().and_then(|tab| tab.panes.get(id)) else { return false };
        let mode = pane.session.input_mode();
        let Some(report) = mode.mouse else { return false };
        let (col, row, _) = pane.layout.cell_at(x, y);
        let at = GridPoint { col, row: row + pane.view.shift };
        let moved = self.mouse.reported != Some((id, at));
        let wanted = match event {
            MouseEvent::Drag => mode.mouse_drag && moved,
            MouseEvent::Move => mode.mouse_motion && moved,
            _ => true,
        };
        if wanted {
            let mods = keymap::modifiers(self.modifiers);
            if let Some(bytes) = encode_mouse(event, at.col, at.row, mods, report) {
                pane.session.write(bytes);
            }
            self.mouse.reported = Some((id, at));
        }
        true
    }

    fn on_mouse_button(&mut self, state: ElementState, button: MouseButton) {
        self.dismiss_tip();
        // A question waits: only its buttons take clicks.
        if self.dialog.is_some() {
            let (x, y) = (self.mouse.position.x as f32, self.mouse.position.y as f32);
            let layout = self.dialog_layout();
            if let (Some(layout), Some((_, dialog)), MouseButton::Left) =
                (layout, self.dialog.as_mut(), button)
            {
                let choice = match state {
                    ElementState::Pressed => {
                        dialog.press(&layout, x, y);
                        None
                    }
                    ElementState::Released => dialog.release(&layout, x, y),
                };
                self.request_redraw();
                if let Some(choice) = choice {
                    self.on_dialog_choice(choice);
                }
            }
            return;
        }
        let Some(ui) = &self.ui else { return };
        let window = Arc::clone(&ui.window);
        let (x, y) = (self.mouse.position.x as f32, self.mouse.position.y as f32);
        let hit = ui.chrome.hit(x, y);
        let slop = DIVIDER_SLOP * window.scale_factor() as f32;
        let geometry = self.geometry().unwrap_or_default();

        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                if let Some(direction) = self.mouse.resize {
                    if let Err(err) = window.drag_resize_window(direction) {
                        log::debug!("resize: {err}");
                    }
                    return;
                }
                self.mouse.pressed = hit;
                match hit {
                    Some(ChromeHit::Caption) => {
                        let now = Instant::now();
                        let double =
                            self.mouse.last_caption_click.is_some_and(|t| now - t < DOUBLE_CLICK);
                        self.mouse.last_caption_click = Some(now);
                        if double {
                            window.set_maximized(!window.is_maximized());
                        } else if let Err(err) = window.drag_window() {
                            log::debug!("drag: {err}");
                        }
                    }
                    Some(ChromeHit::Tab(index)) => self.select_tab(index),
                    Some(_) => {} // Buttons act on release.
                    None => {
                        if let Some(line) = self.sidebar_line_at(x, y) {
                            self.mouse.sidebar_dragging = Some(x - line);
                            return;
                        }
                        if let Some(area) = self.sidebar_area()
                            && area.contains(x, y)
                        {
                            let scale = window.scale_factor() as f32;
                            self.on_sidebar_press(area, scale, x, y);
                            return;
                        }
                        // A click anywhere else takes the keyboard there.
                        self.sidebar.search.focused = false;
                        if let Some((area, scale)) = self.settings_area() {
                            self.settings.press(area, scale, x, y);
                            self.request_redraw();
                            return;
                        }
                        if let Some((panel, layout)) = self.panel_at(x, y) {
                            self.on_files_press(panel, &layout, x, y);
                            return;
                        }
                        // A click anywhere else gives the keyboard back to
                        // the terminal.
                        if self.files_focused.is_some() {
                            self.files_focused = None;
                            self.request_redraw();
                        }
                        if let Some(id) = self.pane_close_at(x, y) {
                            self.mouse.pane_close_pressed = Some(id);
                            return;
                        }
                        if let Some(divider) =
                            geometry.dividers.iter().find(|d| d.grabs(x, y, slop))
                        {
                            self.mouse.dragging = Some(divider.clone());
                            return;
                        }
                        // A click in a pane focuses it and starts a selection there.
                        let Some(id) = geometry.pane_at(x, y) else { return };
                        self.focus_pane(id);
                        if let Some((_, hit)) = self.search_at(x, y) {
                            self.on_search_hit(hit);
                            return;
                        }
                        // The bar stays open, but the terminal gets the keys.
                        if let Some(tab) = self.tabs.active_mut()
                            && let Some(search) = &mut tab.panes.focused_mut().search
                        {
                            search.focused = false;
                        }
                        let Some(pane) = self.focused_pane() else { return };
                        if pane.header.is_some_and(|h| h.contains(x, y)) {
                            return;
                        }
                        // Ctrl+click opens a link, on release.
                        if self.modifiers.control_key()
                            && let Some(link) = self.link_under_pointer()
                        {
                            self.mouse.link_pressed = Some(link);
                            return;
                        }
                        // The program may want the click; with Shift it
                        // selects text here instead, like in every terminal.
                        if !self.modifiers.shift_key()
                            && pane.layout.area.contains(x, y)
                            && pane.session.input_mode().mouse.is_some()
                        {
                            pane.session.clear_selection();
                            self.report_mouse(id, MouseEvent::Press, x, y);
                            self.mouse.reporting = Some(id);
                            self.request_redraw();
                            return;
                        }
                        let (col, row, right) = pane.layout.cell_at(x, y);
                        let row = row + pane.view.shift;
                        pane.session.start_selection(GridPoint { col, row }, right);
                        self.mouse.selecting = true;
                        self.request_redraw();
                    }
                }
            }
            (MouseButton::Left, ElementState::Released) => {
                self.mouse.selecting = false;
                self.mouse.dragging = None;
                self.mouse.sidebar_dragging = None;
                if let Some(id) = self.mouse.reporting.take() {
                    self.report_mouse(id, MouseEvent::Release, x, y);
                    return;
                }
                if let Some((pane, link)) = self.mouse.link_pressed.take() {
                    let under = self.link_under_pointer();
                    if under.is_some_and(|(id, l)| id == pane && l.uri == link.uri) {
                        crate::settings::open_url(&link.uri);
                    }
                    return;
                }
                if self.mouse.files_pressed.is_some() {
                    self.on_files_release(x, y);
                    return;
                }
                if let Some(id) = self.mouse.pane_close_pressed.take() {
                    if self.pane_close_at(x, y) == Some(id) {
                        let tab = self.tabs.active_index();
                        self.close_pane(tab, id);
                    }
                    return;
                }
                if let Some((area, scale)) = self.settings_area() {
                    let outcome = self.settings.release(area, scale, x, y);
                    self.on_settings(outcome);
                }
                let pressed = self.mouse.pressed.take();
                if pressed.is_none() || pressed != hit {
                    return;
                }
                match hit {
                    Some(ChromeHit::Close) => self.close_window(),
                    Some(ChromeHit::Minimize) => window.set_minimized(true),
                    Some(ChromeHit::Maximize) => window.set_maximized(!window.is_maximized()),
                    Some(ChromeHit::NewTab) => self.run_action(Action::NewTab),
                    Some(ChromeHit::Settings) => self.run_action(Action::OpenSettings),
                    Some(ChromeHit::Sidebar) => self.run_action(Action::ToggleSidebar),
                    Some(ChromeHit::CloseTab(index)) => self.close_tab(index),
                    _ => {}
                }
            }
            // Like Windows Terminal: right click copies a selection, or pastes.
            (MouseButton::Right, ElementState::Pressed) if hit.is_none() => {
                if !self.copy_selection() {
                    self.paste();
                }
            }
            (MouseButton::Middle, ElementState::Pressed) => match hit {
                Some(ChromeHit::Tab(index) | ChromeHit::CloseTab(index)) => {
                    self.close_tab(index);
                }
                // Like the terminal tabs: the wheel button closes a file's
                // tab. Elsewhere in a panel it does nothing; on the
                // terminal it pastes.
                None => match self.panel_at(x, y) {
                    Some((panel, layout)) => {
                        let hit = self.tabs.active().map(|t| t.panel(panel).hit(&layout, x, y));
                        if let Some(FileHit::Tab(index) | FileHit::CloseTab(index)) = hit {
                            self.close_file(panel, index);
                        }
                    }
                    None => self.paste(),
                },
                _ => {}
            },
            _ => {}
        }
    }

    fn on_cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        self.mouse.position = position;
        let (x, y) = (position.x as f32, position.y as f32);
        if self.dialog.is_some() {
            let layout = self.dialog_layout();
            if let (Some(layout), Some((_, dialog))) = (layout, self.dialog.as_mut())
                && dialog.set_hover(&layout, x, y)
            {
                self.request_redraw();
            }
            if let Some(ui) = &self.ui
                && self.mouse.cursor != CursorIcon::Default
            {
                ui.window.set_cursor(CursorIcon::Default);
                self.mouse.cursor = CursorIcon::Default;
            }
            return;
        }

        if let Some(grip) = self.mouse.sidebar_dragging {
            if let Some(ui) = &self.ui {
                let scale = ui.window.scale_factor() as f32;
                let window = ui.window.inner_size().width as f32 / scale;
                if self.sidebar.set_width((x - grip) / scale, window) {
                    self.relayout();
                }
            }
            return;
        }
        if let Some(divider) = &self.mouse.dragging {
            if let Some(tab) = self.tabs.active_mut() {
                tab.panes.drag(divider, x, y);
            }
            self.relayout();
            return;
        }

        let Some(ui) = &self.ui else { return };
        let size = ui.window.inner_size();
        let scale = ui.window.scale_factor() as f32;
        let border = window::RESIZE_BORDER * scale;
        let resize = if ui.window.is_maximized() {
            None
        } else {
            window::resize_direction(x, y, size.width as f32, size.height as f32, border)
        };
        self.mouse.resize = resize;
        let hover = if resize.is_some() { None } else { ui.chrome.hit(x, y) };

        // The pointer shows when it can resize the window or move a divider.
        let divider = (resize.is_none() && hover.is_none())
            .then(|| self.geometry())
            .flatten()
            .and_then(|g| g.dividers.into_iter().find(|d| d.grabs(x, y, DIVIDER_SLOP * scale)));
        let files_hit =
            self.panel_at(x, y).filter(|_| resize.is_none()).and_then(|(panel, layout)| {
                Some((panel, self.tabs.active()?.panel(panel).hit(&layout, x, y)))
            });
        let settings_hit = self
            .settings_area()
            .filter(|_| resize.is_none())
            .and_then(|(area, scale)| self.settings.hit(area, scale, x, y));
        let on_link = self.update_link_hover();
        let on_sidebar_line = hover.is_none() && self.sidebar_line_at(x, y).is_some();
        let cursor = match (resize, divider) {
            (Some(direction), _) => resize_cursor(direction),
            (None, _) if on_sidebar_line => CursorIcon::EwResize,
            (None, Some(d)) if d.axis == Axis::Row => CursorIcon::EwResize,
            (None, Some(_)) => CursorIcon::NsResize,
            (None, None) if matches!(files_hit, Some((_, FileHit::Text(_)))) => CursorIcon::Text,
            (None, None) if matches!(files_hit, Some((_, FileHit::Link(_)))) => CursorIcon::Pointer,
            (None, None) if on_link || settings_hit.is_some() => CursorIcon::Pointer,
            (None, None) => CursorIcon::Default,
        };
        if let Some(ui) = &self.ui
            && cursor != self.mouse.cursor
        {
            ui.window.set_cursor(cursor);
            self.mouse.cursor = cursor;
        }

        if self.settings.set_hover(settings_hit) {
            self.request_redraw();
        }
        if hover != self.mouse.hover {
            self.mouse.hover = hover;
            self.request_redraw();
        }
        let area = self.sidebar_area().filter(|_| resize.is_none());
        let button = area.and_then(|area| Sidebar::button_at(area, scale, x, y));
        let mut changed = self.sidebar.set_button_hover(button);
        changed |= match self.sidebar.view {
            SidebarView::Files => {
                let row = area.and_then(|area| self.sidebar.row_at(area, scale, x, y));
                self.sidebar.set_hover(row)
            }
            SidebarView::Search => {
                let search = &mut self.sidebar.search;
                let hit = area.and_then(|area| search.hit(Sidebar::body(area, scale), scale, x, y));
                search.set_hover(hit)
            }
        };
        if changed {
            self.request_redraw();
        }
        // Only the buttons change when hovered: text under the pointer does not.
        let files_hover =
            files_hit.filter(|(_, hit)| !matches!(hit, FileHit::Text(_) | FileHit::Panel));
        if files_hover != self.mouse.files_hover {
            self.mouse.files_hover = files_hover;
            self.request_redraw();
        }
        if self.mouse.files_selecting
            && let Some(panel) = self.files_focused
            && let Some((_, layout)) = self.panel_layout(panel)
            && let Some(tab) = self.tabs.active_mut()
            && let Some(pos) = tab.panel(panel).pos_at(&layout, x, y)
        {
            tab.panel_mut(panel).click(pos, true, &layout);
            self.request_redraw();
        }
        let search_hover = self.search_at(x, y);
        if search_hover != self.mouse.search_hover {
            self.mouse.search_hover = search_hover;
            self.request_redraw();
        }
        let close_hover = self.pane_close_at(x, y);
        if close_hover != self.mouse.pane_close_hover {
            self.mouse.pane_close_hover = close_hover;
            self.request_redraw();
        }

        if let Some(id) = self.mouse.reporting {
            self.report_mouse(id, MouseEvent::Drag, x, y);
        } else if !self.mouse.selecting
            && resize.is_none()
            && let Some(id) = self.geometry().and_then(|g| g.pane_at(x, y))
            && self
                .tabs
                .active()
                .and_then(|tab| tab.panes.get(id))
                .is_some_and(|pane| pane.layout.area.contains(x, y))
        {
            self.report_mouse(id, MouseEvent::Move, x, y);
        }

        if self.mouse.selecting
            && let Some(pane) = self.focused_pane()
        {
            let (col, row, right) = pane.layout.cell_at(x, y);
            let row = row + pane.view.shift;
            pane.session.update_selection(GridPoint { col, row }, right);
            self.request_redraw();
        }
    }

    fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) {
        if self.dialog.is_some() {
            return;
        }
        // Ctrl+wheel zooms, like Warp and browsers: one step a notch.
        if self.modifiers.control_key() {
            let up = match delta {
                MouseScrollDelta::LineDelta(_, y) => y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32,
            };
            if up > 0.0 {
                self.run_action(Action::FontBigger);
            } else if up < 0.0 {
                self.run_action(Action::FontSmaller);
            }
            return;
        }
        let Some(ui) = &self.ui else { return };
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * f32::from(self.config.scrollback.wheel_lines),
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / ui.cell.height,
        } + self.mouse.scroll_remainder;
        let whole = lines.trunc();
        self.mouse.scroll_remainder = lines - whole;
        let whole = whole as i32;
        if whole == 0 {
            return;
        }

        let (x, y) = (self.mouse.position.x as f32, self.mouse.position.y as f32);
        if let Some(area) = self.sidebar_area()
            && area.contains(x, y)
        {
            let scale = ui.window.scale_factor() as f32;
            match self.sidebar.view {
                SidebarView::Files => self.sidebar.scroll(whole, area, scale),
                SidebarView::Search => {
                    let body = Sidebar::body(area, scale);
                    self.sidebar.search.scroll(whole, body, scale);
                }
            }
            self.request_redraw();
            return;
        }
        if let Some((area, scale)) = self.settings_area() {
            self.settings.wheel(whole, area, scale, x, y);
            self.request_redraw();
            return;
        }
        if let Some((panel, layout)) = self.panel_at(x, y) {
            if let Some(tab) = self.tabs.active_mut() {
                tab.panel_mut(panel).scroll(whole, &layout);
            }
            self.request_redraw();
            return;
        }
        // The pane under the pointer scrolls, focused or not.
        let under = self.geometry().and_then(|g| g.pane_at(x, y));
        let Some(tab) = self.tabs.active() else { return };
        let pane = under.and_then(|id| tab.panes.get(id)).unwrap_or_else(|| tab.panes.focused());
        let session = &pane.session;
        let mode = session.input_mode();
        if let Some(report) = mode.mouse {
            // The program takes the mouse: one report per notch, and it
            // decides how far that scrolls.
            let per_notch = match delta {
                MouseScrollDelta::LineDelta(..) => self.config.scrollback.wheel_lines.max(1),
                MouseScrollDelta::PixelDelta(_) => 1,
            };
            let notches = (whole.unsigned_abs() as usize / usize::from(per_notch)).max(1);
            let (col, row, _) = pane.layout.cell_at(x, y);
            let row = row + pane.view.shift;
            let mods = keymap::modifiers(self.modifiers);
            let event = if whole > 0 { MouseEvent::WheelUp } else { MouseEvent::WheelDown };
            if let Some(bytes) = encode_mouse(event, col, row, mods, report) {
                session.write(bytes.repeat(notches));
            }
        } else if mode.alternate_scroll {
            // Full-screen apps (vim, less) get arrow keys instead.
            let key = if whole > 0 { TermNamedKey::Up } else { TermNamedKey::Down };
            let no_mods = keymap::modifiers(ModifiersState::empty());
            if let Some(bytes) = encode_key(TermKey::Named(key), no_mods, mode) {
                session.write(bytes.repeat(whole.unsigned_abs() as usize));
            }
        } else {
            session.scroll(whole);
            self.request_redraw();
        }
    }
}

/// Whether an image was copied, e.g. a screenshot.
#[cfg(windows)]
fn clipboard_has_image() -> bool {
    clipboard_win::is_format_avail(clipboard_win::formats::CF_DIB)
}

/// Elsewhere Ctrl+V reaches the program, which looks for the image itself.
#[cfg(not(windows))]
fn clipboard_has_image() -> bool {
    false
}

fn shell_command(config: &Config) -> Option<ShellCommand> {
    let configured = &config.shell;
    configured
        .program
        .clone()
        .map(|program| ShellCommand::new(program, configured.args.clone()))
        .or_else(lytra_term_terminal::default_shell)
}

fn syntax(config: &Config) -> Syntax {
    // Without a known shell the system starts the user's own.
    let unknown = if cfg!(windows) { Syntax::PowerShell } else { Syntax::Posix };
    shell_command(config).map_or(unknown, |shell| shell.syntax())
}

/// What a frame shows of one pane.
struct PaneFrame<'a> {
    pane: &'a Pane,
    focused: bool,
    spans: Vec<(std::ops::Range<usize>, Kind)>,
    suggestion: Option<String>,
    loading: Option<String>,
    cursor_visible: bool,
    /// The cursor of the search bar shows.
    search_cursor: bool,
    search_hover: Option<search::Hit>,
    /// The pointer is on the X of its bar.
    close_hovered: bool,
}

/// Returns the cursor of what takes the keys in the pane, if it is in view.
fn paint_pane<'a>(
    p: &mut Painter<'_>,
    theme: &Theme,
    frame: &'a PaneFrame<'_>,
    scale: f32,
    mono: TextStyle,
) -> Option<Caret<'a>> {
    let pane = frame.pane;
    let layout = pane.layout;
    let [x, y] = layout.content_origin;
    if let Some(header) = pane.header {
        let (title, hovered) = (pane.title(), frame.close_hovered);
        chrome::paint_pane_header(p, theme, header, scale, title, frame.focused, hovered);
    }
    if pane.ready {
        let (screen, row_h) = (&pane.snapshot, layout.cell.height);
        // Rows scrolled out of view (under the title bar) are skipped.
        let shifted = [x, y - f32::from(pane.view.shift) * row_h];
        blocks::paint_backgrounds(p, screen, theme, layout.area, shifted, row_h, scale);
        p.grid(layout.content_origin, screen, pane.view.shift);
    }
    let mut searching = None;
    if let Some(search) = &pane.search {
        let bar = search::Bar::layout(layout.area, scale);
        let caret = bar.paint(p, theme, scale, search, frame.search_cursor, frame.search_hover);
        searching = search.focused.then_some(caret);
    }
    let typing = match layout.input {
        Some(rect) => {
            let view = BoxView {
                rect,
                text_x: x,
                scale,
                cell_height: layout.cell.height,
                view: &pane.view,
                branch: pane.branch.name(),
                strip: pane.full_screen,
                editor: &pane.editor,
                spans: &frame.spans,
                suggestion: frame.suggestion.as_deref(),
                menu: if frame.focused { pane.menu.as_ref() } else { None },
                cursor_visible: frame.cursor_visible,
                loading: frame.loading.as_deref(),
            };
            input_box::paint(p, theme, &view)
        }
        None => {
            if let Some(message) = &frame.loading {
                let size = layout.cell.height * 0.75;
                let style = TextStyle { font: FontKind::Mono, size, color: theme.accent };
                p.text(x, y, message, style);
            }
            None
        }
    };
    searching.or(typing).or_else(|| program_caret(pane, theme, mono))
}

/// The cursor of the program in the terminal, if it is in view.
fn program_caret<'a>(pane: &Pane, theme: &Theme, mono: TextStyle) -> Option<Caret<'a>> {
    let layout = pane.layout;
    let (col, row) = pane.snapshot.caret.filter(|_| pane.ready)?;
    let row = row.checked_sub(pane.view.shift).filter(|row| *row < layout.visible_rows)?;
    let [left, top] = layout.content_origin;
    let CellSize { width, height } = layout.cell;
    Some(Caret {
        x: left + f32::from(col) * width,
        y: top + f32::from(row) * height,
        h: height,
        left,
        right: left + f32::from(layout.grid.cols) * width,
        style: mono,
        background: theme.background,
        column: Some(width),
        after: None,
    })
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.ui.is_none()
            && let Err(err) = self.create_ui(event_loop)
        {
            self.fail(event_loop, err);
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Session(id, event) => self.handle_session_event(id, event),
            AppEvent::ConfigChanged => self.reload_config(),
            AppEvent::FoundInFiles(batch) => {
                self.sidebar.search.receive(batch);
                self.request_redraw();
            }
            AppEvent::OpenTab(folder) => self.open_tab_from_outside(folder),
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close_window(),
            WindowEvent::RedrawRequested => self.render(),
            WindowEvent::Resized(PhysicalSize { width, height }) => {
                if let Some(ui) = &mut self.ui {
                    ui.renderer.resize(PixelSize::new(width, height));
                }
                self.relayout();
                // Draw right away so the window never shows stale content.
                self.render();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.reload_font(),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.update_link_hover();
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if focused {
                    handoff::remember_window();
                } else {
                    self.preedit = None;
                }
                self.ime_area = None;
                self.blink.reset(Instant::now());
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                self.dismiss_tip();
                // The input method has the keys until it is done.
                if self.preedit.is_some() {
                    return;
                }
                if let Some((_, dialog)) = &mut self.dialog {
                    if let Some(choice) = dialog.key(&event.logical_key, self.modifiers) {
                        self.on_dialog_choice(choice);
                    }
                    self.request_redraw();
                    return;
                }
                // The file panel has the keyboard: its keys first, then the
                // app's shortcuts; nothing reaches the shell.
                if self.typing_panel().is_some() {
                    let text = event.text.as_ref().map(|t| t.as_str());
                    if let Some(key) = keymap::doc_key(&event.logical_key, text, self.modifiers)
                        && self.on_files_key(key)
                    {
                        return;
                    }
                    if let Some(action) = keymap::shortcut(&event.logical_key, self.modifiers)
                        && action != Action::Find
                    {
                        self.run_action(action);
                    }
                    return;
                }
                // Programs on the whole screen have their own Ctrl+F (a page
                // down in vim and less).
                let full_screen = self.focused_pane().is_some_and(|pane| pane.full_screen);
                if let Some(action) = keymap::shortcut(&event.logical_key, self.modifiers)
                    && !(action == Action::Find && full_screen)
                {
                    self.run_action(action);
                    return;
                }
                if self.sidebar.typing() {
                    let text = event.text.as_ref().map(|t| t.as_str());
                    if let Some(key) = keymap::editor_key(&event.logical_key, text, self.modifiers)
                    {
                        self.on_file_search_key(key);
                    }
                    return;
                }
                if let Some((area, scale)) = self.settings_area() {
                    let key = &event.logical_key;
                    let outcome = self.settings.key(key, self.modifiers, area, scale);
                    self.on_settings(outcome);
                    return;
                }
                if self.search_focused() {
                    let text = event.text.as_ref().map(|t| t.as_str());
                    if let Some(key) = keymap::editor_key(&event.logical_key, text, self.modifiers)
                    {
                        self.on_search_key(key);
                    }
                    return;
                }
                if self.at_prompt() {
                    let text = event.text.as_ref().map(|t| t.as_str());
                    if let Some(key) = keymap::editor_key(&event.logical_key, text, self.modifiers)
                    {
                        self.on_editor_key(key);
                    }
                } else if let Some(session) = self.active_session()
                    && let Some(bytes) =
                        keymap::encode(&event, self.modifiers, session.input_mode())
                {
                    log::debug!("key to the shell: {:?}", event.logical_key);
                    session.write_user_input(bytes);
                }
            }
            WindowEvent::Ime(event) => self.on_ime(event),
            WindowEvent::MouseInput { state, button, .. } => {
                self.on_mouse_button(state, button);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved(position);
                self.update_tip();
            }
            WindowEvent::CursorLeft { .. } => {
                self.sidebar.set_button_hover(None);
                self.sidebar.set_hover(None);
                self.sidebar.search.set_hover(None);
                self.settings.set_hover(None);
                self.mouse.files_hover = None;
                self.mouse.search_hover = None;
                self.mouse.pane_close_hover = None;
                self.mouse.rest = Rest::default();
                // Nowhere: Ctrl must not light up a link the pointer left.
                self.mouse.position = PhysicalPosition::new(-1.0, -1.0);
                self.update_link_hover();
                self.mouse.hover = None;
                self.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => self.on_mouse_wheel(delta),
            _ => {}
        }
    }

    /// Frame pacing: many output bursts within one frame interval become a
    /// single redraw, and nothing at all is drawn while idle.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_requested || event_loop.exiting() {
            leave(event_loop);
            return;
        }
        // The input box cursor blinks while the window has the focus, also
        // while the shell starts (the cursor shows under the message).
        let now = Instant::now();
        let starting = self.focused_pane().is_some_and(|pane| !pane.ready);
        let typing = self.at_prompt()
            || self.files_focused.is_some()
            || self.search_focused()
            || self.sidebar.typing();
        let blinking = self.focused && (typing || starting);
        if blinking && self.blink.visible(now) != self.cursor_shown {
            self.pacer.pending = true;
        }
        let tip_at = self.mouse.rest.next_change(now);
        if self.tip_shown != self.mouse.rest.shows(now) {
            self.pacer.pending = true;
        }
        // A program may have changed the branch right after the last frame.
        let mut branch_at = None;
        if let Some(tab) = self.tabs.active_mut() {
            for (_, pane) in tab.panes.iter_mut() {
                self.pacer.pending |= pane.branch.check(now);
                branch_at = branch_at.into_iter().chain(pane.branch.next_check()).min();
            }
        }
        if !self.pacer.pending {
            let blink_at = self.blink.next_change(now).filter(|_| blinking);
            match blink_at.into_iter().chain(tip_at).chain(branch_at).min() {
                Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
                None => event_loop.set_control_flow(ControlFlow::Wait),
            }
            return;
        }
        let next = self.pacer.last_frame + Duration::from_millis(1000 / MAX_FPS);
        if Instant::now() >= next {
            if let Some(ui) = &self.ui {
                ui.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        }
    }
}

/// "Save changes?" for the files in `names`.
fn unsaved_dialog(names: &[String]) -> Dialog {
    let (files, save) = match names {
        [one] => (one.clone(), "Save"),
        _ => (format!("{} files: {}", names.len(), names.join(", ")), "Save all"),
    };
    Dialog::new(
        dialog::ICON_SAVE,
        "Save changes?",
        vec![Line::strong(files), Line::plain("Your changes are lost if you don't save them.")],
        vec![(Choice::Save, save), (Choice::Discard, "Don't save"), (Choice::Cancel, "Cancel")],
    )
}

/// "Close tab?" while `commands` still run. `tabs` is how many tabs the
/// window has: closing the last one closes the window.
fn running_dialog(closing: &Closing, commands: &[String], tabs: usize) -> Dialog {
    let title = match closing {
        Closing::Window => "Close the window?",
        Closing::Tab { .. } | Closing::Pane { .. } if tabs == 1 => "Close the window?",
        Closing::Pane { .. } => "Close this pane?",
        _ => "Close this tab?",
    };
    let what = match commands {
        [_] => "This is still running:".to_owned(),
        _ => format!("{} programs are still running:", commands.len()),
    };
    Dialog::new(
        dialog::ICON_RUNNING,
        title,
        vec![Line::plain(what), Line::strong(commands.join("  ·  "))],
        vec![(Choice::Close, "Close"), (Choice::Cancel, "Cancel")],
    )
}

/// "Reset all settings?", with the ones that change.
fn reset_dialog(names: &[&str]) -> Dialog {
    let mut lines = vec![Line::plain("These go back to their defaults:")];
    lines.extend(names.iter().map(|name| Line::strong(*name)));
    lines.push(Line::plain("Your own themes are kept."));
    Dialog::new(
        dialog::ICON_RESET,
        "Reset all settings?",
        lines,
        vec![(Choice::Reset, "Reset all"), (Choice::Cancel, "Cancel")],
    )
}

fn resize_cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
        ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
    }
}

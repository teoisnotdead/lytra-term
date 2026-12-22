//! Keyboard: app shortcuts and translation of winit key events into the
//! terminal layer's key types.

use crate::files::DocKey;
use crate::panes::Direction;
use lytra_term_terminal::{
    InputMode, Key as TermKey, Modifiers, NamedKey as TermNamedKey, encode_key,
};
use lytra_ui_text::buffer::Motion;
use lytra_ui_text::editor::Edit;
use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// Something the app does in response to a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewTab,
    /// Closes the focused pane; the tab too when it is the last one.
    ClosePane,
    /// Splits the focused pane: the new one goes to its right.
    SplitRight,
    /// Splits the focused pane: the new one goes below it.
    SplitDown,
    /// Moves the focus to the pane on that side.
    FocusPane(Direction),
    NextTab,
    PreviousTab,
    SelectTab(usize),
    Copy,
    /// Ctrl+C: copies when there is a selection, otherwise sends ^C.
    CopyOrInterrupt,
    Paste,
    ScrollPageUp,
    ScrollPageDown,
    FontBigger,
    FontSmaller,
    FontReset,
    /// Searches the text of the focused pane.
    Find,
    /// Searches the files of the folder, in the sidebar.
    FindInFiles,
    /// Opens the settings tab.
    OpenSettings,
    /// Shows or hides the file explorer.
    ToggleSidebar,
}

/// App shortcut bound to a key press, if any.
///
/// Kept separate from the event plumbing so the bindings are easy to read
/// and test; a configurable keymap can replace this table later.
pub fn shortcut(key: &Key, mods: ModifiersState) -> Option<Action> {
    let ctrl = mods.control_key();
    let shift = mods.shift_key();
    let alt = mods.alt_key();

    if let Key::Named(named) = key {
        return match (named, ctrl, shift, alt) {
            (NamedKey::Tab, true, false, false) => Some(Action::NextTab),
            (NamedKey::Tab, true, true, false) => Some(Action::PreviousTab),
            (NamedKey::PageUp, false, true, false) => Some(Action::ScrollPageUp),
            (NamedKey::PageDown, false, true, false) => Some(Action::ScrollPageDown),
            // Alt+arrows like Windows Terminal, Ctrl+Alt+arrows like Warp.
            (NamedKey::ArrowLeft, _, false, true) => Some(Action::FocusPane(Direction::Left)),
            (NamedKey::ArrowRight, _, false, true) => Some(Action::FocusPane(Direction::Right)),
            (NamedKey::ArrowUp, _, false, true) => Some(Action::FocusPane(Direction::Up)),
            (NamedKey::ArrowDown, _, false, true) => Some(Action::FocusPane(Direction::Down)),
            _ => None,
        };
    }

    let Key::Character(text) = key else {
        return None;
    };
    let ch = text.chars().next()?.to_ascii_lowercase();

    match (ch, ctrl, shift, alt) {
        ('t', true, true, false) => Some(Action::NewTab),
        ('w', true, true, false) => Some(Action::ClosePane),
        ('d', true, true, false) => Some(Action::SplitRight),
        ('e', true, true, false) => Some(Action::SplitDown),
        ('c', true, true, false) => Some(Action::Copy),
        ('c', true, false, false) => Some(Action::CopyOrInterrupt),
        ('v', true, true, false) => Some(Action::Paste),
        ('v', true, false, false) if cfg!(windows) => Some(Action::Paste),
        ('=' | '+', true, _, false) => Some(Action::FontBigger),
        ('-', true, false, false) => Some(Action::FontSmaller),
        ('0', true, false, false) => Some(Action::FontReset),
        ('f', true, false, false) => Some(Action::Find),
        ('f', true, true, false) => Some(Action::FindInFiles),
        (',', true, false, false) => Some(Action::OpenSettings),
        ('b', true, true, false) => Some(Action::ToggleSidebar),
        ('1'..='9', false, false, true) => Some(Action::SelectTab(ch as usize - '1' as usize)),
        _ => None,
    }
}

/// The keys of an action, as its button's tooltip shows them.
pub fn keys(action: Action) -> Option<&'static str> {
    Some(match action {
        Action::NewTab => "Ctrl+Shift+T",
        Action::ClosePane => "Ctrl+Shift+W",
        Action::FindInFiles => "Ctrl+Shift+F",
        Action::OpenSettings => "Ctrl+,",
        Action::ToggleSidebar => "Ctrl+Shift+B",
        Action::SelectTab(index) => {
            const TABS: [&str; 9] =
                ["Alt+1", "Alt+2", "Alt+3", "Alt+4", "Alt+5", "Alt+6", "Alt+7", "Alt+8", "Alt+9"];
            return TABS.get(index).copied();
        }
        // No button has these.
        _ => return None,
    })
}

pub fn modifiers(state: ModifiersState) -> Modifiers {
    Modifiers { shift: state.shift_key(), ctrl: state.control_key(), alt: state.alt_key() }
}

/// Bytes a key press sends to the shell, or `None` if it sends nothing.
pub fn encode(event: &KeyEvent, mods: ModifiersState, mode: InputMode) -> Option<Vec<u8>> {
    let term_mods = modifiers(mods);

    if let Key::Named(named) = &event.logical_key
        && let Some(key) = named_key(*named)
    {
        return encode_key(TermKey::Named(key), term_mods, mode);
    }

    // With Ctrl held, some platforms report the control character as text;
    // use the unmodified key so Ctrl+letter is encoded consistently.
    if term_mods.ctrl
        && !term_mods.alt
        && let Key::Character(base) = event.key_without_modifiers()
    {
        return encode_key(TermKey::Text(base.as_str()), term_mods, mode);
    }

    // `text` is the layout-aware result (dead keys, AltGr, Shift), which is
    // what the user expects to type. Alt still adds its ESC prefix.
    let text = event.text.as_ref()?;
    encode_key(TermKey::Text(text.as_str()), term_mods, mode)
}

/// What a key press does in the input box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorKey {
    Edit(Edit),
    Insert(String),
    Submit,
    /// Opens the history, or moves up in the open list.
    Up,
    Down,
    /// Completes the word at the cursor, or moves down in the list.
    Tab,
    BackTab,
}

/// Maps a key press to an input box command. `text` is the layout-aware text
/// of the key (see [`encode`]); `None` means the key does nothing there.
pub fn editor_key(key: &Key, text: Option<&str>, mods: ModifiersState) -> Option<EditorKey> {
    let ctrl = mods.control_key();
    if let Key::Named(named) = key {
        let edit = match named {
            NamedKey::Enter => return Some(EditorKey::Submit),
            NamedKey::Space => return Some(EditorKey::Insert(" ".into())),
            NamedKey::Tab if mods.shift_key() => return Some(EditorKey::BackTab),
            NamedKey::Tab => return Some(EditorKey::Tab),
            NamedKey::ArrowLeft if ctrl => Edit::WordLeft,
            NamedKey::ArrowRight if ctrl => Edit::WordRight,
            NamedKey::ArrowLeft => Edit::Left,
            NamedKey::ArrowRight => Edit::Right,
            NamedKey::ArrowUp => return Some(EditorKey::Up),
            NamedKey::ArrowDown => return Some(EditorKey::Down),
            NamedKey::Home => Edit::Home,
            NamedKey::End => Edit::End,
            NamedKey::Backspace if ctrl => Edit::BackspaceWord,
            NamedKey::Backspace => Edit::Backspace,
            NamedKey::Delete if ctrl => Edit::DeleteWord,
            NamedKey::Delete => Edit::Delete,
            NamedKey::Escape => Edit::Clear,
            _ => return None,
        };
        return Some(EditorKey::Edit(edit));
    }
    // Ctrl+letter is a shortcut, not text, unless AltGr (Ctrl+Alt) typed it.
    if ctrl && !mods.alt_key() {
        return match key {
            Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                Some(EditorKey::Edit(Edit::BackspaceWord))
            }
            _ => None,
        };
    }
    let text = text.filter(|t| !t.chars().any(char::is_control))?;
    Some(EditorKey::Insert(text.to_owned()))
}

fn named_key(key: NamedKey) -> Option<TermNamedKey> {
    let key = match key {
        NamedKey::Enter => TermNamedKey::Enter,
        NamedKey::Backspace => TermNamedKey::Backspace,
        NamedKey::Tab => TermNamedKey::Tab,
        NamedKey::Escape => TermNamedKey::Escape,
        NamedKey::Space => TermNamedKey::Space,
        NamedKey::ArrowUp => TermNamedKey::Up,
        NamedKey::ArrowDown => TermNamedKey::Down,
        NamedKey::ArrowLeft => TermNamedKey::Left,
        NamedKey::ArrowRight => TermNamedKey::Right,
        NamedKey::Home => TermNamedKey::Home,
        NamedKey::End => TermNamedKey::End,
        NamedKey::PageUp => TermNamedKey::PageUp,
        NamedKey::PageDown => TermNamedKey::PageDown,
        NamedKey::Insert => TermNamedKey::Insert,
        NamedKey::Delete => TermNamedKey::Delete,
        NamedKey::F1 => TermNamedKey::F(1),
        NamedKey::F2 => TermNamedKey::F(2),
        NamedKey::F3 => TermNamedKey::F(3),
        NamedKey::F4 => TermNamedKey::F(4),
        NamedKey::F5 => TermNamedKey::F(5),
        NamedKey::F6 => TermNamedKey::F(6),
        NamedKey::F7 => TermNamedKey::F(7),
        NamedKey::F8 => TermNamedKey::F(8),
        NamedKey::F9 => TermNamedKey::F(9),
        NamedKey::F10 => TermNamedKey::F(10),
        NamedKey::F11 => TermNamedKey::F(11),
        NamedKey::F12 => TermNamedKey::F(12),
        _ => return None,
    };
    Some(key)
}

/// What a key press does in the file panel, when it has the keyboard.
/// `None`: not the panel's key (app shortcuts may still take it).
pub fn doc_key(key: &Key, text: Option<&str>, mods: ModifiersState) -> Option<DocKey> {
    let (ctrl, shift, alt) = (mods.control_key(), mods.shift_key(), mods.alt_key());
    if let Key::Named(named) = key {
        let to = |motion| Some(DocKey::Move(motion, shift));
        return match named {
            NamedKey::ArrowLeft => to(if ctrl { Motion::WordLeft } else { Motion::Left }),
            NamedKey::ArrowRight => to(if ctrl { Motion::WordRight } else { Motion::Right }),
            NamedKey::ArrowUp if !alt => to(Motion::Up),
            NamedKey::ArrowDown if !alt => to(Motion::Down),
            NamedKey::Home => to(if ctrl { Motion::DocStart } else { Motion::Home }),
            NamedKey::End => to(if ctrl { Motion::DocEnd } else { Motion::End }),
            NamedKey::PageUp if !shift || !ctrl => Some(DocKey::PageUp(shift)),
            NamedKey::PageDown if !shift || !ctrl => Some(DocKey::PageDown(shift)),
            NamedKey::Enter => Some(DocKey::Newline),
            NamedKey::Tab if !ctrl => Some(DocKey::Tab),
            NamedKey::Backspace => Some(DocKey::Backspace(ctrl)),
            NamedKey::Delete => Some(DocKey::Delete(ctrl)),
            NamedKey::Escape => Some(DocKey::Escape),
            NamedKey::Space if !ctrl => Some(DocKey::Insert(" ".into())),
            _ => None,
        };
    }
    if ctrl && !alt {
        let Key::Character(c) = key else { return None };
        return match (c.to_lowercase().as_str(), shift) {
            ("s", false) => Some(DocKey::Save),
            ("z", false) => Some(DocKey::Undo),
            ("z", true) | ("y", false) => Some(DocKey::Redo),
            ("a", false) => Some(DocKey::SelectAll),
            ("c", false) => Some(DocKey::Copy),
            ("x", false) => Some(DocKey::Cut),
            ("v", false) => Some(DocKey::Paste),
            ("w", false) => Some(DocKey::CloseDoc),
            // Ctrl+= and other shortcuts are the app's: never text.
            _ => None,
        };
    }
    // Ctrl+Alt is AltGr on many layouts (@, {, [): text.
    text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        .map(|t| DocKey::Insert(t.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltips_tell_the_real_keys() {
        let mut actions = vec![
            Action::NewTab,
            Action::ClosePane,
            Action::FindInFiles,
            Action::OpenSettings,
            Action::ToggleSidebar,
        ];
        actions.extend((0..9).map(Action::SelectTab));
        for action in actions {
            let text = keys(action).expect("keys");
            let mut mods = ModifiersState::empty();
            let mut key = "";
            for part in text.split('+') {
                match part {
                    "Ctrl" => mods |= ModifiersState::CONTROL,
                    "Shift" => mods |= ModifiersState::SHIFT,
                    "Alt" => mods |= ModifiersState::ALT,
                    other => key = other,
                }
            }
            assert_eq!(shortcut(&ch(key), mods), Some(action), "{text}");
        }
        assert_eq!(keys(Action::SelectTab(9)), None);
    }

    #[test]
    fn doc_keys() {
        let none = ModifiersState::empty();
        let ctrl = ModifiersState::CONTROL;
        let shift = ModifiersState::SHIFT;
        assert_eq!(doc_key(&ch("s"), Some("\u{13}"), ctrl), Some(DocKey::Save));
        assert_eq!(doc_key(&ch("z"), None, ctrl), Some(DocKey::Undo));
        assert_eq!(doc_key(&ch("Z"), None, ctrl | shift), Some(DocKey::Redo));
        assert_eq!(doc_key(&ch("y"), None, ctrl), Some(DocKey::Redo));
        assert_eq!(doc_key(&ch("="), Some("="), ctrl), None, "font size stays a shortcut");
        assert_eq!(doc_key(&ch("t"), None, ctrl | shift), None, "new tab stays a shortcut");
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(doc_key(&left, None, ctrl | shift), Some(DocKey::Move(Motion::WordLeft, true)));
        let home = Key::Named(NamedKey::Home);
        assert_eq!(doc_key(&home, None, ctrl), Some(DocKey::Move(Motion::DocStart, false)));
        assert_eq!(doc_key(&ch("ñ"), Some("ñ"), none), Some(DocKey::Insert("ñ".into())));
        let altgr = ModifiersState::CONTROL | ModifiersState::ALT;
        assert_eq!(doc_key(&ch("@"), Some("@"), altgr), Some(DocKey::Insert("@".into())));
        let tab = Key::Named(NamedKey::Tab);
        assert_eq!(doc_key(&tab, None, ctrl), None, "Ctrl+Tab switches tabs");
    }

    #[test]
    fn editor_keys() {
        let none = ModifiersState::empty();
        let ctrl = ModifiersState::CONTROL;
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(editor_key(&enter, Some("\r"), none), Some(EditorKey::Submit));
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(editor_key(&left, None, ctrl), Some(EditorKey::Edit(Edit::WordLeft)));
        let tab = Key::Named(NamedKey::Tab);
        assert_eq!(editor_key(&tab, Some("\t"), none), Some(EditorKey::Tab));
        assert_eq!(editor_key(&tab, None, ModifiersState::SHIFT), Some(EditorKey::BackTab));
        let up = Key::Named(NamedKey::ArrowUp);
        assert_eq!(editor_key(&up, None, none), Some(EditorKey::Up));
        assert_eq!(editor_key(&ch("a"), Some("a"), none), Some(EditorKey::Insert("a".into())));
        assert_eq!(editor_key(&ch("a"), Some("\u{1}"), ctrl), None, "Ctrl+A is not text");
        let altgr = ModifiersState::CONTROL | ModifiersState::ALT;
        assert_eq!(editor_key(&ch("@"), Some("@"), altgr), Some(EditorKey::Insert("@".into())));
    }

    fn ch(s: &str) -> Key {
        Key::Character(s.into())
    }

    const CTRL: ModifiersState = ModifiersState::CONTROL;
    const CTRL_SHIFT: ModifiersState = ModifiersState::CONTROL.union(ModifiersState::SHIFT);

    #[test]
    fn tab_shortcuts() {
        assert_eq!(shortcut(&ch("T"), CTRL_SHIFT), Some(Action::NewTab));
        assert_eq!(shortcut(&ch("W"), CTRL_SHIFT), Some(Action::ClosePane));
        assert_eq!(shortcut(&Key::Named(NamedKey::Tab), CTRL), Some(Action::NextTab));
        assert_eq!(shortcut(&Key::Named(NamedKey::Tab), CTRL_SHIFT), Some(Action::PreviousTab));
        assert_eq!(shortcut(&ch("3"), ModifiersState::ALT), Some(Action::SelectTab(2)));
    }

    #[test]
    fn pane_shortcuts() {
        assert_eq!(shortcut(&ch("D"), CTRL_SHIFT), Some(Action::SplitRight));
        assert_eq!(shortcut(&ch("E"), CTRL_SHIFT), Some(Action::SplitDown));
        let left = Key::Named(NamedKey::ArrowLeft);
        let left_pane = Some(Action::FocusPane(Direction::Left));
        assert_eq!(shortcut(&left, ModifiersState::ALT), left_pane);
        assert_eq!(shortcut(&left, CTRL.union(ModifiersState::ALT)), left_pane);
        assert_eq!(shortcut(&left, CTRL), None, "Ctrl+Left moves by word");
    }

    #[test]
    fn clipboard_shortcuts() {
        assert_eq!(shortcut(&ch("C"), CTRL_SHIFT), Some(Action::Copy));
        assert_eq!(shortcut(&ch("c"), CTRL), Some(Action::CopyOrInterrupt));
        assert_eq!(shortcut(&ch("V"), CTRL_SHIFT), Some(Action::Paste));
    }

    #[test]
    fn plain_typing_is_not_a_shortcut() {
        assert_eq!(shortcut(&ch("t"), ModifiersState::empty()), None);
        assert_eq!(shortcut(&ch("t"), CTRL), None);
        // AltGr (Ctrl+Alt) combinations must reach the shell.
        let altgr = ModifiersState::CONTROL.union(ModifiersState::ALT);
        assert_eq!(shortcut(&ch("2"), altgr), None);
    }
}

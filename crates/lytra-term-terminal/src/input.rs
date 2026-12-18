//! Encoding of key presses and pastes into the bytes a shell expects.
//!
//! This module knows nothing about the windowing library: the UI layer maps
//! its own key events to [`Key`] and [`Modifiers`]. That keeps the encoding
//! pure and unit-testable.

/// A key press, already mapped from the windowing library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key<'a> {
    /// Text produced by the key (layout-aware), e.g. `"a"`, `"Ñ"`, `"@"`.
    Text(&'a str),
    Named(NamedKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// Function key `F1..=F12`.
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Modifiers {
    /// xterm modifier parameter (`1 + shift + 2*alt + 4*ctrl`), or `None`
    /// when no modifier is held.
    fn xterm_param(self) -> Option<u8> {
        let value = u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl);
        (value != 0).then_some(value + 1)
    }
}

/// Terminal modes that change how input is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InputMode {
    /// DECCKM: arrows send `ESC O x` instead of `ESC [ x`.
    pub app_cursor: bool,
    /// Pasted text is wrapped in `ESC [200~ ... ESC [201~`.
    pub bracketed_paste: bool,
    /// A full-screen program (vim, less) is showing: the mouse wheel should
    /// send arrow keys instead of scrolling the history.
    pub alternate_scroll: bool,
    /// The program asked for the mouse: clicks and the wheel go to it.
    pub mouse: Option<MouseReport>,
    /// It also wants the movement while a button is held.
    pub mouse_drag: bool,
    /// And the movement with no button held.
    pub mouse_motion: bool,
}

/// What the mouse did, for the left button and the wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Press,
    Release,
    /// Moved with the button held.
    Drag,
    /// Moved with no button held.
    Move,
    /// One notch of the wheel.
    WheelUp,
    WheelDown,
}

/// How a program wants to hear about the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseReport {
    /// `ESC [ M` and one byte per value: only the first 223 cells.
    Legacy,
    /// `ESC [ <` and decimal numbers (mode 1006).
    Sgr,
}

/// Bytes to send to the PTY for a key press, or `None` if the key produces
/// nothing.
pub fn encode_key(key: Key<'_>, mods: Modifiers, mode: InputMode) -> Option<Vec<u8>> {
    match key {
        Key::Text(text) => encode_text(text, mods),
        Key::Named(named) => encode_named(named, mods, mode),
    }
}

/// Bytes to send for pasted text, honoring bracketed-paste mode.
pub fn encode_paste(text: &str, mode: InputMode) -> Vec<u8> {
    if mode.bracketed_paste {
        // Strip ESC so pasted text cannot end the bracket early and inject
        // commands.
        let clean: String = text.chars().filter(|&c| c != '\x1b').collect();
        let mut out = Vec::with_capacity(clean.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(clean.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// Bytes that report the mouse over a cell (from 0), or `None` when the
/// cell is out of reach of the encoding.
pub fn encode_mouse(
    event: MouseEvent,
    col: u16,
    row: u16,
    mods: Modifiers,
    report: MouseReport,
) -> Option<Vec<u8>> {
    let mods = 4 * u8::from(mods.shift) + 8 * u8::from(mods.alt) + 16 * u8::from(mods.ctrl);
    let button = mods
        + match (event, report) {
            // The old encoding does not say which button was released.
            (MouseEvent::Release, MouseReport::Legacy) => 3,
            (MouseEvent::Press | MouseEvent::Release, _) => 0,
            (MouseEvent::Drag, _) => 32,
            (MouseEvent::Move, _) => 35,
            (MouseEvent::WheelUp, _) => 64,
            (MouseEvent::WheelDown, _) => 65,
        };
    match report {
        MouseReport::Sgr => {
            let (col, row) = (u32::from(col) + 1, u32::from(row) + 1);
            let end = if event == MouseEvent::Release { 'm' } else { 'M' };
            Some(format!("\x1b[<{button};{col};{row}{end}").into_bytes())
        }
        MouseReport::Legacy => {
            let cell = |n: u16| u8::try_from(n).ok()?.checked_add(33);
            Some(vec![0x1b, b'[', b'M', 32 + button, cell(col)?, cell(row)?])
        }
    }
}

fn encode_text(text: &str, mods: Modifiers) -> Option<Vec<u8>> {
    if text.is_empty() {
        return None;
    }
    // On Windows AltGr is reported as Ctrl+Alt. Keys like AltGr+2 = '@' on a
    // Spanish layout must go through as plain text.
    if mods.ctrl && mods.alt {
        return Some(text.as_bytes().to_vec());
    }
    if mods.ctrl {
        let mut chars = text.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && let Some(byte) = ctrl_byte(c)
        {
            return Some(prefix_alt(vec![byte], mods.alt));
        }
    }
    Some(prefix_alt(text.as_bytes().to_vec(), mods.alt))
}

/// Control code produced by Ctrl + `c`, following xterm conventions.
fn ctrl_byte(c: char) -> Option<u8> {
    let byte = match c {
        'a'..='z' => c as u8 - b'a' + 1,
        'A'..='Z' => c as u8 - b'A' + 1,
        '@' | ' ' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    };
    Some(byte)
}

fn prefix_alt(mut bytes: Vec<u8>, alt: bool) -> Vec<u8> {
    if alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

fn encode_named(key: NamedKey, mods: Modifiers, mode: InputMode) -> Option<Vec<u8>> {
    let param = mods.xterm_param();
    let bytes = match key {
        // A new line in programs that edit text of several lines, such as
        // Claude Code. They are told apart by their bracketed paste: to the
        // others these are just Enter.
        NamedKey::Enter if (mods.shift || mods.ctrl) && mode.bracketed_paste => b"\x1b\r".to_vec(),
        NamedKey::Enter => prefix_alt(b"\r".to_vec(), mods.alt),
        NamedKey::Escape => prefix_alt(b"\x1b".to_vec(), mods.alt),
        NamedKey::Space if mods.ctrl => prefix_alt(vec![0], mods.alt),
        NamedKey::Space => prefix_alt(b" ".to_vec(), mods.alt),
        NamedKey::Backspace if mods.ctrl => prefix_alt(vec![0x08], mods.alt),
        NamedKey::Backspace => prefix_alt(vec![0x7f], mods.alt),
        NamedKey::Tab if mods.shift => b"\x1b[Z".to_vec(),
        NamedKey::Tab => prefix_alt(b"\t".to_vec(), mods.alt),
        NamedKey::Up => cursor_key(b'A', param, mode),
        NamedKey::Down => cursor_key(b'B', param, mode),
        NamedKey::Right => cursor_key(b'C', param, mode),
        NamedKey::Left => cursor_key(b'D', param, mode),
        NamedKey::Home => cursor_key(b'H', param, mode),
        NamedKey::End => cursor_key(b'F', param, mode),
        NamedKey::Insert => tilde_key(2, param),
        NamedKey::Delete => tilde_key(3, param),
        NamedKey::PageUp => tilde_key(5, param),
        NamedKey::PageDown => tilde_key(6, param),
        NamedKey::F(n @ 1..=4) => {
            let letter = b"PQRS"[usize::from(n - 1)];
            match param {
                Some(p) => format!("\x1b[1;{p}{}", letter as char).into_bytes(),
                None => vec![0x1b, b'O', letter],
            }
        }
        NamedKey::F(n @ 5..=12) => {
            const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            tilde_key(CODES[usize::from(n - 5)], param)
        }
        NamedKey::F(_) => return None,
    };
    Some(bytes)
}

fn cursor_key(letter: u8, param: Option<u8>, mode: InputMode) -> Vec<u8> {
    match param {
        Some(p) => format!("\x1b[1;{p}{}", letter as char).into_bytes(),
        None if mode.app_cursor => vec![0x1b, b'O', letter],
        None => vec![0x1b, b'[', letter],
    }
}

fn tilde_key(code: u8, param: Option<u8>) -> Vec<u8> {
    match param {
        Some(p) => format!("\x1b[{code};{p}~").into_bytes(),
        None => format!("\x1b[{code}~").into_bytes(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false };
    const CTRL: Modifiers = Modifiers { shift: false, ctrl: true, alt: false };
    const ALT: Modifiers = Modifiers { shift: false, ctrl: false, alt: true };
    const NORMAL: InputMode = InputMode {
        app_cursor: false,
        bracketed_paste: false,
        alternate_scroll: false,
        mouse: None,
        mouse_drag: false,
        mouse_motion: false,
    };

    fn key(k: Key<'_>, m: Modifiers) -> Vec<u8> {
        encode_key(k, m, NORMAL).expect("key produces bytes")
    }

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(key(Key::Text("ñ"), NONE), "ñ".as_bytes());
    }

    #[test]
    fn ctrl_letters_become_control_codes() {
        assert_eq!(key(Key::Text("c"), CTRL), vec![0x03]);
        assert_eq!(key(Key::Text("D"), CTRL), vec![0x04]);
        assert_eq!(key(Key::Text("["), CTRL), vec![0x1b]);
    }

    #[test]
    fn altgr_text_is_not_treated_as_ctrl() {
        let altgr = Modifiers { shift: false, ctrl: true, alt: true };
        assert_eq!(key(Key::Text("@"), altgr), b"@");
    }

    #[test]
    fn alt_prefixes_escape() {
        assert_eq!(key(Key::Text("b"), ALT), b"\x1bb");
    }

    #[test]
    fn arrows_follow_cursor_mode_and_modifiers() {
        assert_eq!(key(Key::Named(NamedKey::Up), NONE), b"\x1b[A");
        let app = InputMode { app_cursor: true, ..NORMAL };
        assert_eq!(encode_key(Key::Named(NamedKey::Up), NONE, app), Some(b"\x1bOA".to_vec()));
        assert_eq!(key(Key::Named(NamedKey::Right), CTRL), b"\x1b[1;5C");
    }

    #[test]
    fn function_and_editing_keys() {
        assert_eq!(key(Key::Named(NamedKey::F(1)), NONE), b"\x1bOP");
        assert_eq!(key(Key::Named(NamedKey::F(5)), NONE), b"\x1b[15~");
        assert_eq!(key(Key::Named(NamedKey::Delete), NONE), b"\x1b[3~");
        assert_eq!(key(Key::Named(NamedKey::Backspace), NONE), vec![0x7f]);
        assert_eq!(encode_key(Key::Named(NamedKey::F(13)), NONE, NORMAL), None);
    }

    #[test]
    fn shift_enter_is_a_new_line_where_text_has_several() {
        let shift = Modifiers { shift: true, ..NONE };
        let editing = InputMode { bracketed_paste: true, ..NORMAL };
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(encode_key(enter, shift, editing), Some(b"\x1b\r".to_vec()));
        assert_eq!(encode_key(enter, CTRL, editing), Some(b"\x1b\r".to_vec()));
        assert_eq!(encode_key(enter, NONE, editing), Some(b"\r".to_vec()));
        assert_eq!(encode_key(enter, shift, NORMAL), Some(b"\r".to_vec()));
    }

    #[test]
    fn mouse_reports() {
        use MouseEvent::{Drag, Move, Press, Release, WheelDown, WheelUp};
        use MouseReport::{Legacy, Sgr};
        assert_eq!(encode_mouse(Press, 4, 20, NONE, Sgr), Some(b"\x1b[<0;5;21M".to_vec()));
        assert_eq!(encode_mouse(Release, 4, 20, NONE, Sgr), Some(b"\x1b[<0;5;21m".to_vec()));
        assert_eq!(encode_mouse(Drag, 0, 0, NONE, Sgr), Some(b"\x1b[<32;1;1M".to_vec()));
        assert_eq!(encode_mouse(Move, 0, 0, CTRL, Sgr), Some(b"\x1b[<51;1;1M".to_vec()));
        assert_eq!(encode_mouse(Release, 0, 0, NONE, Legacy), Some(b"\x1b[M\x23!!".to_vec()));
        assert_eq!(encode_mouse(WheelUp, 0, 4, NONE, Sgr), Some(b"\x1b[<64;1;5M".to_vec()));
        assert_eq!(encode_mouse(WheelDown, 299, 0, ALT, Sgr), Some(b"\x1b[<73;300;1M".to_vec()));
        assert_eq!(encode_mouse(WheelUp, 0, 1, NONE, Legacy), Some(b"\x1b[M\x60\x21\x22".to_vec()));
        assert_eq!(encode_mouse(WheelUp, 223, 0, NONE, Legacy), None);
    }

    #[test]
    fn paste_normalizes_newlines_or_brackets() {
        assert_eq!(encode_paste("a\r\nb\nc", NORMAL), b"a\rb\rc");
        let bracketed = InputMode { bracketed_paste: true, ..NORMAL };
        assert_eq!(encode_paste("x\x1by", bracketed), b"\x1b[200~xy\x1b[201~");
    }
}

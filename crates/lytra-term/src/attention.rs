//! When a program in the background deserves a look.

/// Whether a title says its program is working. Claude Code, and others,
/// put a spinner first while they work ("◐ Fix the tests") and take it away
/// when they finish or stop to ask ("✳ Fix the tests").
pub fn says_working(title: &str) -> bool {
    title.trim_start().starts_with(is_spinner)
}

fn is_spinner(ch: char) -> bool {
    // Turning circles, and the braille dots of most command line spinners.
    matches!(ch, '◐'..='◓' | '◴'..='◷' | '\u{2801}'..='\u{28ff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spinner_means_working() {
        assert!(says_working("◐ Claude Code"));
        assert!(says_working("◑ Fix the tests"));
        assert!(says_working("⠙ npm install"));
        assert!(!says_working("✳ Claude Code"));
        assert!(!says_working("~\\Desktop\\lytra-term"));
        assert!(!says_working(""));
    }
}

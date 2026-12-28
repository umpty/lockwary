//! The one place where text from a lock file becomes text for a terminal,
//! a report or a comment.

use std::fmt::Write as _;

use crate::url;

const LONGEST: usize = 200;

/// Hides logins in addresses, writes control and invisible characters out, and
/// says when it cut something off.
pub(crate) fn clean(text: &str) -> String {
    let masked = url::mask(text);
    let mut out = String::with_capacity(masked.len());
    let mut shown = 0;
    let mut cut = 0;
    for character in masked.chars() {
        if shown >= LONGEST {
            cut += 1;
            continue;
        }
        shown += 1;
        if hidden(character) {
            _ = write!(out, "\\u{{{:x}}}", u32::from(character));
        } else {
            out.push(character);
        }
    }
    if cut > 0 {
        _ = write!(out, " (+{cut} more characters)");
    }
    out
}

fn hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            u32::from(character),
            0x00ad
                | 0x034f
                | 0x061c
                | 0x115f..=0x1160
                | 0x17b4..=0x17b5
                | 0x180b..=0x180f
                | 0x200b..=0x200f
                | 0x2028..=0x202f
                | 0x205f..=0x206f
                | 0x3164
                | 0xfe00..=0xfe0f
                | 0xfeff
                | 0xfff9..=0xfffb
                | 0xe0000..=0xe0fff
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_terminal_codes_out() {
        assert_eq!(clean("a\u{1b}[31mb"), "a\\u{1b}[31mb");
        assert_eq!(clean("a\u{9b}b\nc"), "a\\u{9b}b\\u{a}c");
        assert_eq!(clean("x\u{202e}y\u{200b}"), "x\\u{202e}y\\u{200b}");
    }

    #[test]
    fn hides_logins_and_cuts_long_names() {
        assert_eq!(clean("https://u:p@h.test/x"), "https://***@h.test/x");
        let long = "a".repeat(250);
        assert!(clean(&long).ends_with("(+50 more characters)"));
    }

    #[test]
    fn keeps_ordinary_unicode() {
        assert_eq!(clean("na\u{ef}ve \u{4e2d}"), "na\u{ef}ve \u{4e2d}");
    }
}

use core::fmt;

use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

pub(crate) fn path(path: &Path) -> impl fmt::Display + '_ {
    #[repr(transparent)]
    struct Format(OsStr);

    impl Format {
        fn new(s: &OsStr) -> &Self {
            // SAFETY: repr(transparent)
            unsafe { &*(s as *const OsStr as *const Format) }
        }
    }

    impl fmt::Display for Format {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            for chunk in self.0.as_encoded_bytes().utf8_chunks() {
                f.write_str(chunk.valid())?;

                for &b in chunk.invalid() {
                    write!(f, "\\u{{{:04x}}}", b)?;
                }
            }

            Ok(())
        }
    }

    Format::new(path.as_os_str())
}

pub(crate) fn escape(s: &OsStr) -> Cow<'_, str> {
    let Some(s) = s.to_str() else {
        return Cow::Borrowed("<non-utf8>");
    };

    escape_str(s)
}

pub(crate) fn escape_str(s: &str) -> Cow<'_, str> {
    let mut o = String::new();

    let s = 'escape: {
        for (n, c) in s.char_indices() {
            if escape_in_bash(c).is_some() {
                o.push_str(&s[..n]);
                break 'escape &s[n..];
            }
        }

        return Cow::Borrowed(s);
    };

    for c in s.chars() {
        if let Some(s) = escape_in_bash(c) {
            o.push_str(s);
        } else {
            o.push(c);
        }
    }

    Cow::Owned(o)
}

pub(crate) fn escape_in_bash(c: char) -> Option<&'static str> {
    match c {
        ' ' => Some("\\ "),
        '"' => Some("\\\""),
        '\'' => Some("\\'"),
        '\\' => Some("\\\\"),
        '$' => Some("\\$"),
        '`' => Some("\\`"),
        '&' => Some("\\&"),
        '|' => Some("\\|"),
        ';' => Some("\\;"),
        '<' => Some("\\<"),
        '>' => Some("\\>"),
        '!' => Some("\\!"),
        '(' => Some("\\("),
        ')' => Some("\\)"),
        '[' => Some("\\["),
        ']' => Some("\\]"),
        _ => None,
    }
}

/// Formats a command as it would be typed into a shell.
pub(crate) struct FormatCommand<'a>(pub(crate) &'a Command);

impl fmt::Display for FormatCommand<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", escape(self.0.get_program()))?;

        for arg in self.0.get_args() {
            write!(f, " {}", escape(arg))?;
        }

        Ok(())
    }
}

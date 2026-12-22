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

/// Quotes `s` unless every character in it is known to mean itself to a shell.
pub(crate) fn escape_str(s: &str) -> Cow<'_, str> {
    let safe = |c: char| c.is_alphanumeric() || "-_./,:+@%=".contains(c);

    // zsh expands a word starting with `=` to the path of a command.
    if !s.is_empty() && !s.starts_with('=') && s.chars().all(safe) {
        return Cow::Borrowed(s);
    }

    Cow::Owned(format!("'{}'", s.replace('\'', "'\\''")))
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

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::{FormatCommand, escape_str};

    #[test]
    fn safe_words_are_left_as_they_are() {
        for s in ["ffmpeg", "-b:a", "320k", "/music/Björk/01.mp3", "a=b"] {
            assert_eq!(escape_str(s), s);
        }
    }

    #[test]
    fn everything_else_is_quoted() {
        for c in " \t\n\"$`\\&|;<>!()[]*?#~{}^".chars() {
            let s = format!("a{c}b");
            assert_eq!(escape_str(&s), format!("'{s}'"), "{c:?}");
        }

        assert_eq!(escape_str(""), "''");
        assert_eq!(escape_str("=ls"), "'=ls'");
        assert_eq!(escape_str("it's"), r"'it'\''s'");
    }

    #[test]
    fn commands_quote_each_word() {
        let mut command = Command::new("ffmpeg");
        command.args(["-i", "My Song?.flac", ""]);

        let formatted = FormatCommand(&command).to_string();
        assert_eq!(formatted, "ffmpeg -i 'My Song?.flac' ''");
    }
}

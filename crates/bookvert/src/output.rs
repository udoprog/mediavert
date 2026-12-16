use core::fmt;

use std::io;

use termcolor::{ColorSpec, WriteColor};

use crate::error::{Context, Message, Result};

/// Terminal output whose write errors carry [`Message::WritingOutput`].
pub(crate) struct Output<W>(pub(crate) W);

impl<W> Output<W>
where
    W: WriteColor,
{
    pub(crate) fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> Result<()> {
        self.0.write_fmt(args).context(Message::WritingOutput)
    }

    pub(crate) fn set_color(&mut self, spec: &ColorSpec) -> Result<()> {
        self.0.set_color(spec).context(Message::WritingOutput)
    }

    pub(crate) fn reset(&mut self) -> Result<()> {
        self.0.reset().context(Message::WritingOutput)
    }

    pub(crate) fn with(&mut self, f: impl FnOnce(&mut W) -> io::Result<()>) -> Result<()> {
        f(&mut self.0).context(Message::WritingOutput)
    }
}

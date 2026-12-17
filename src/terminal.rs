use std::{
    env,
    io::{self, IsTerminal},
};

#[derive(Clone, Copy)]
pub(crate) struct Terminal {
    interactive: bool,
    color: bool,
}

impl Terminal {
    pub(crate) fn detect() -> Self {
        let interactive = io::stdout().is_terminal()
            && io::stderr().is_terminal()
            && env::var_os("TERM").is_none_or(|value| value != "dumb");
        let color = interactive && env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
        Self { interactive, color }
    }

    pub(crate) fn heading(self, label: &str) {
        if self.interactive {
            println!("{}", self.paint("1;36", &format!("◆ {label}")));
        } else {
            println!("{label}");
        }
    }

    pub(crate) fn error(self, error: &anyhow::Error) {
        if self.interactive {
            eprintln!("{} {error:#}", self.paint("1;31", "✖ kornik:"));
        } else {
            eprintln!("kornik: {error:#}");
        }
    }

    pub(crate) fn progress(self, operation: &'static str, total: usize) -> Progress {
        Progress {
            terminal: self,
            operation,
            total,
            completed: 0,
        }
    }

    fn paint(self, style: &str, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{style}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

pub(crate) struct Progress {
    terminal: Terminal,
    operation: &'static str,
    total: usize,
    completed: usize,
}

impl Progress {
    pub(crate) fn step(
        &mut self,
        label: &str,
        action: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.render(label);
        action()?;
        self.completed += 1;
        Ok(())
    }

    pub(crate) fn finish(&self) {
        self.render("Done");
    }

    fn render(&self, label: &str) {
        if !self.terminal.interactive || self.total == 0 {
            return;
        }
        const WIDTH: usize = 12;
        let filled = self.completed * WIDTH / self.total;
        let complete = self.completed == self.total;
        let (style, icon) = if complete {
            ("1;32", "✓")
        } else {
            ("1;36", "◆")
        };
        let operation = self
            .terminal
            .paint(style, &format!("{icon} {}", self.operation));
        let bar = self.terminal.paint(style, &"━".repeat(filled));
        let remaining = self.terminal.paint("2", &"─".repeat(WIDTH - filled));
        eprintln!(
            "{operation}  {bar}{remaining}  {}/{}  {label}",
            self.completed, self.total
        );
    }
}

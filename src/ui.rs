use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

pub fn section(title: &str) {
    println!("\n{title}");
}

pub fn item(mark: char, name: &str, detail: &str) {
    println!("  {mark} {name:<12} {detail}");
}

pub struct Reporter {
    tty: bool,
    total: usize,
    done: usize,
    turns: usize,
    redactions: usize,
    started: Instant,
    last_draw: Instant,
    last_len: usize,
}

impl Default for Reporter {
    fn default() -> Self {
        Self::new()
    }
}

impl Reporter {
    pub fn new() -> Self {
        Self {
            tty: std::io::stderr().is_terminal(),
            total: 0,
            done: 0,
            turns: 0,
            redactions: 0,
            started: Instant::now(),
            last_draw: Instant::now() - Duration::from_secs(1),
            last_len: 0,
        }
    }

    pub fn update(&mut self, done: usize, total: usize, turns: usize, redactions: usize) {
        self.total = total;
        self.done = done;
        self.turns = turns;
        self.redactions = redactions;
        let now = Instant::now();
        if self.tty {
            if now - self.last_draw < Duration::from_millis(100) && done < total {
                return;
            }
        } else if done < total && now - self.last_draw < Duration::from_secs(5) {
            return;
        }
        self.last_draw = now;
        let elapsed = self.started.elapsed().as_secs();
        let line = if self.tty {
            let width = 24usize;
            let filled = done.saturating_mul(width).checked_div(total).unwrap_or(0);
            format!(
                "  {}{} {done}/{total} files · {turns} turns · {elapsed}s",
                "█".repeat(filled),
                "░".repeat(width - filled)
            )
        } else {
            format!("  {done}/{total} files · {turns} turns · {elapsed}s")
        };
        self.draw(&line, self.tty);
    }

    fn draw(&mut self, line: &str, carriage: bool) {
        let mut err = std::io::stderr().lock();
        if carriage {
            let padding = self.last_len.saturating_sub(line.chars().count());
            let _ = write!(err, "\r{line}{}", " ".repeat(padding));
        } else {
            let _ = writeln!(err, "{line}");
        }
        let _ = err.flush();
        self.last_len = line.chars().count();
    }

    pub fn finish(&mut self, summary: &str) {
        if self.tty {
            let mut err = std::io::stderr().lock();
            let _ = write!(err, "\r{}\r", " ".repeat(self.last_len));
            let _ = err.flush();
        }
        println!("{summary}");
    }
}

/// Minimal ANSI styling that disappears when stdout is not a terminal.
pub struct Style {
    enabled: bool,
}

impl Style {
    pub fn detect() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let no_clicolor = std::env::var("CLICOLOR").ok().as_deref() == Some("0");
        let dumb = std::env::var("TERM").ok().as_deref() == Some("dumb");
        let forced = std::env::var_os("FORCE_COLOR").is_some()
            || std::env::var_os("CLICOLOR_FORCE").is_some();
        Self {
            enabled: if forced {
                !dumb
            } else {
                !no_color && !no_clicolor && !dumb && std::io::stdout().is_terminal()
            },
        }
    }

    pub fn plain() -> Self {
        Self { enabled: false }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn cyan(&self, text: &str) -> String {
        self.paint("36", text)
    }

    pub fn green(&self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }

    pub fn accent(&self, text: &str) -> String {
        self.paint("1;36", text)
    }

    pub fn match_text(&self, text: &str) -> String {
        self.paint("1;33", text)
    }
}

/// Run a short-lived operation behind a braille spinner on stderr.
/// Disabled for non-TTYs, CI, and NO_ANIMATION=1 so pipes stay clean.
pub fn with_spinner<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let enabled = std::io::stderr().is_terminal()
        && std::env::var_os("NO_ANIMATION").is_none()
        && std::env::var_os("CI").is_none()
        && std::env::var("TERM").ok().as_deref() != Some("dumb");
    if !enabled {
        return f();
    }

    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let text = label.to_string();
    let handle = std::thread::spawn(move || {
        let frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let mut i = 0usize;
        while !worker_stop.load(Ordering::Relaxed) {
            let mut err = std::io::stderr().lock();
            let _ = write!(err, "\r\x1b[2K  {} {}", frames[i % frames.len()], text);
            let _ = err.flush();
            i += 1;
            std::thread::sleep(Duration::from_millis(70));
        }
    });

    let started = Instant::now();
    let result = f();
    let minimum = Duration::from_millis(140);
    if started.elapsed() < minimum {
        std::thread::sleep(minimum - started.elapsed());
    }
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let mut err = std::io::stderr().lock();
    let _ = write!(err, "\r\x1b[2K");
    let _ = err.flush();
    result
}

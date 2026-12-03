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

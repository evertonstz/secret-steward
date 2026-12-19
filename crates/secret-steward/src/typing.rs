//! Asks for something secret in this terminal. The person sees that typing, pasting and deleting work: some stars and,
//! under them, how many characters there are, never the characters.

use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
};

use rpassword::ConfigBuilder;
use zeroize::Zeroizing;

/// More characters than this only raise the number. A line that wraps could not be deleted again: a backspace does not
/// go up a line.
const STARS_MAX: usize = 24;

const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const CYAN: &str = "\x1b[36m";
const PLAIN: &str = "\x1b[0m";
const CLEAR_REST: &str = "\x1b[K";
const UP: &str = "\x1b[A";

/// Stands between rpassword and the terminal: it draws both lines again for each star that rpassword adds or takes back.
struct Lines<W> {
    label: String,
    at_least: usize,
    count: usize,
    out: W,
}

impl<W: Write> Lines<W> {
    fn draw(&mut self) -> io::Result<()> {
        let shown = self.count.min(STARS_MAX);
        let (stars, indent) = (
            "*".repeat(shown),
            " ".repeat(self.label.len() - self.label.trim_start().len()),
        );
        let (color, count) = match self.count {
            0 => (DIM, "nothing typed yet".into()),
            1 => (GREEN, "1 character".into()),
            n => (GREEN, format!("{n} characters")),
        };
        let (color, count) = if self.count > 0 && self.count < self.at_least {
            (YELLOW, format!("{count}, at least {}", self.at_least))
        } else {
            (color, count)
        };
        // Back up at the end, with the cursor behind the last star.
        write!(
            self.out,
            "\r{BOLD}{}{PLAIN}{CYAN}{stars}{PLAIN}{CLEAR_REST}\n\r{indent}{color}{count}{PLAIN}{CLEAR_REST}{UP}\r\x1b[{}C",
            self.label,
            self.label.chars().count() + shown
        )
    }
}

impl<W: Write> Write for Lines<W> {
    /// rpassword writes a star for each character, "\x08 \x08" for each one taken back, and a line break at the end.
    #[allow(clippy::naive_bytecount)] // A handful of bytes.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let of = |b: u8| buf.iter().filter(|x| **x == b).count();
        self.count = (self.count + of(b'*')).saturating_sub(of(0x08) / 2);
        self.draw()?;
        if of(b'\n') > 0 {
            // Below the count.
            self.out.write_all(b"\n\n")?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The count is yellow until there are `at_least` characters; whoever calls decides what to do with fewer. Ctrl-C ends
/// the program, with the terminal as it was.
pub fn read(label: &str, at_least: usize) -> io::Result<Zeroizing<String>> {
    let out: File = OpenOptions::new().write(true).open("/dev/tty")?;
    let mut lines = Lines {
        label: label.to_owned(),
        at_least,
        count: 0,
        out,
    };
    lines.draw()?;
    let config = ConfigBuilder::new()
        .password_feedback_mask('*')
        .output_writer(lines)
        .build();
    rpassword::read_password_with_config(config).map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both lines as last drawn after these writes, with their colours.
    fn drawn(writes: &[&str], at_least: usize) -> (String, String) {
        let mut lines = Lines {
            label: "  Value: ".into(),
            at_least,
            count: 0,
            out: Vec::new(),
        };
        for w in writes {
            lines.write_all(w.as_bytes()).unwrap();
        }
        let all = String::from_utf8(lines.out).unwrap();
        let start = all.rfind(&format!("\r{BOLD}")).unwrap();
        let (first, rest) = all[start + 1..].split_once("\n\r").unwrap();
        let (second, _) = rest.split_once(CLEAR_REST).unwrap();
        (first.to_owned(), second.to_owned())
    }

    /// The same without colours.
    fn shown(writes: &[&str]) -> (String, String) {
        let plain = |t: String| {
            [BOLD, DIM, GREEN, YELLOW, CYAN, PLAIN, CLEAR_REST]
                .iter()
                .fold(t, |t, code| t.replace(code, ""))
        };
        let (a, b) = drawn(writes, 1);
        (plain(a), plain(b))
    }

    fn lines(a: &str, b: &str) -> (String, String) {
        (a.to_owned(), b.to_owned())
    }

    #[test]
    fn the_lines_follow_typing_and_deleting() {
        let empty = lines("  Value: ", "  nothing typed yet");
        assert_eq!(shown(&["*"]), lines("  Value: *", "  1 character"));
        assert_eq!(
            shown(&["*", "*", "*"]),
            lines("  Value: ***", "  3 characters")
        );
        assert_eq!(
            shown(&["*", "*", "\x08 \x08"]),
            lines("  Value: *", "  1 character")
        );
        assert_eq!(shown(&["*", "*", "\x08 \x08\x08 \x08"]), empty);
        assert_eq!(shown(&["\x08 \x08"]), empty);
    }

    #[test]
    fn a_long_value_stays_on_one_line_and_still_counts() {
        let long = vec!["*"; 180];
        let full = format!("  Value: {}", "*".repeat(24));
        assert_eq!(shown(&long), lines(&full, "  180 characters"));
        let mut less = long;
        less.push("\x08 \x08");
        assert_eq!(shown(&less), lines(&full, "  179 characters"));
    }

    #[test]
    fn the_count_is_yellow_until_it_is_enough() {
        let count = |n: usize| drawn(&vec!["*"; n], 16).1;
        assert_eq!(
            count(15),
            format!("  {YELLOW}15 characters, at least 16{PLAIN}")
        );
        assert_eq!(count(16), format!("  {GREEN}16 characters{PLAIN}"));
    }
}

//! Asks for something secret in this terminal. The person sees that typing, pasting and deleting work: some stars and how
//! many characters there are, never the characters.

use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
};

use rpassword::ConfigBuilder;
use zeroize::Zeroizing;

/// More characters than this only raise the number. A line that wraps could not be deleted again: a backspace does not
/// go up a line.
const STARS_MAX: usize = 24;

/// Stands between rpassword and the terminal: it draws the whole line again for each star that rpassword adds or takes
/// back.
struct Line<W> {
    label: String,
    count: usize,
    out: W,
}

impl<W: Write> Line<W> {
    fn draw(&mut self) -> io::Result<()> {
        let stars = "*".repeat(self.count.min(STARS_MAX));
        let count = match self.count {
            0 => String::new(),
            1 => " \x1b[2m1 character\x1b[0m".into(),
            n => format!(" \x1b[2m{n} characters\x1b[0m"),
        };
        // To the start of the line, and at the end clear what a longer line left.
        write!(self.out, "\r{}{stars}{count}\x1b[K", self.label)
    }
}

impl<W: Write> Write for Line<W> {
    /// rpassword writes a star for each character, "\x08 \x08" for each one taken back, and a line break at the end.
    #[allow(clippy::naive_bytecount)] // A handful of bytes.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let of = |b: u8| buf.iter().filter(|x| **x == b).count();
        self.count = (self.count + of(b'*')).saturating_sub(of(0x08) / 2);
        self.draw()?;
        if of(b'\n') > 0 {
            self.out.write_all(b"\n")?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Ctrl-C ends the program, with the terminal as it was.
pub fn read(label: &str) -> io::Result<Zeroizing<String>> {
    let out: File = OpenOptions::new().write(true).open("/dev/tty")?;
    let mut line = Line {
        label: label.to_owned(),
        count: 0,
        out,
    };
    line.draw()?;
    let config = ConfigBuilder::new()
        .password_feedback_mask('*')
        .output_writer(line)
        .build();
    rpassword::read_password_with_config(config).map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a terminal shows after these writes: the last line drawn, without colours.
    fn shown(writes: &[&str]) -> String {
        let mut line = Line {
            label: "Value: ".into(),
            count: 0,
            out: Vec::new(),
        };
        for w in writes {
            line.write_all(w.as_bytes()).unwrap();
        }
        let all = String::from_utf8(line.out).unwrap();
        let last = all.trim_end_matches('\n').rsplit('\r').next().unwrap();
        assert!(last.ends_with("\x1b[K"));
        ["\x1b[2m", "\x1b[0m", "\x1b[K"]
            .iter()
            .fold(last.to_owned(), |t, code| t.replace(code, ""))
    }

    #[test]
    fn the_line_follows_typing_and_deleting() {
        assert_eq!(shown(&["*"]), "Value: * 1 character");
        assert_eq!(shown(&["*", "*", "*"]), "Value: *** 3 characters");
        assert_eq!(shown(&["*", "*", "\x08 \x08"]), "Value: * 1 character");
        assert_eq!(shown(&["*", "*", "\x08 \x08\x08 \x08"]), "Value: ");
        assert_eq!(shown(&["\x08 \x08"]), "Value: ");
    }

    #[test]
    fn a_long_value_stays_on_one_line_and_still_counts() {
        let long = vec!["*"; 180];
        let text = shown(&long);
        assert_eq!(text, format!("Value: {} 180 characters", "*".repeat(24)));
        let mut less = long;
        less.push("\x08 \x08");
        assert!(shown(&less).ends_with(" 179 characters"));
    }
}

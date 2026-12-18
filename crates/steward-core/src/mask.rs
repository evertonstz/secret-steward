//! Takes values out of output, also when a value arrives in pieces.

use base64::{Engine as _, engine::general_purpose as b64};
use zeroize::Zeroizing;

use crate::Secret;

/// A shorter value matches by chance, so it is not looked for.
pub const MIN_VALUE: usize = 4;
const MIN_ENCODED: usize = 8;

#[derive(Default)]
pub struct Masker {
    /// What to look for and what to write instead, longest first, so a value that holds another goes whole.
    needles: Vec<(Zeroizing<Vec<u8>>, Vec<u8>)>,
    held: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Masker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Masker")
            .field("needles", &self.needles.len())
            .finish_non_exhaustive()
    }
}

fn hex(bytes: &[u8], upper: bool) -> Vec<u8> {
    let digits: &[u8; 16] = if upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    bytes
        .iter()
        .flat_map(|b| [digits[usize::from(b >> 4)], digits[usize::from(b & 15)]])
        .collect()
}

/// `keep`: punctuation a URL encoder leaves alone. Encoders differ, so more than one form is looked for.
fn url(bytes: &[u8], keep: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for b in bytes {
        if b.is_ascii_alphanumeric() || keep.contains(b) {
            out.push(*b);
        } else {
            out.push(b'%');
            out.extend(hex(&[*b], true));
        }
    }
    out
}

/// The value inside a JSON string. Encoders differ: `slash` is for those that write `/` as `\/` (PHP), `ascii` for those
/// that write every non-ASCII character as `\uXXXX` (Python by default). `None` when `ascii` is asked for a value that
/// is not text: such a value has no `\u` form.
fn json(bytes: &[u8], slash: bool, ascii: bool) -> Option<Vec<u8>> {
    let text = if ascii {
        Some(std::str::from_utf8(bytes).ok()?)
    } else {
        None
    };
    let mut out = Vec::new();
    let escape = |b: u8, out: &mut Vec<u8>| match b {
        b'"' | b'\\' => out.extend([b'\\', b]),
        b'/' if slash => out.extend(b"\\/"),
        b'\n' => out.extend(b"\\n"),
        b'\t' => out.extend(b"\\t"),
        b'\r' => out.extend(b"\\r"),
        8 => out.extend(b"\\b"),
        12 => out.extend(b"\\f"),
        0..32 => out.extend(format!("\\u{b:04x}").bytes()),
        _ => out.push(b),
    };
    match text {
        Some(text) => {
            for c in text.chars() {
                if c.is_ascii() {
                    escape(c as u8, &mut out);
                } else {
                    let mut units = [0; 2];
                    for u in c.encode_utf16(&mut units) {
                        out.extend(format!("\\u{u:04x}").bytes());
                    }
                }
            }
        }
        None => bytes.iter().for_each(|b| escape(*b, &mut out)),
    }
    Some(out)
}

fn forms(value: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![value.to_vec()];
    for (slash, ascii) in [(false, false), (true, false), (false, true), (true, true)] {
        out.extend(json(value, slash, ascii));
    }
    if value.len() >= MIN_ENCODED {
        out.push(b64::STANDARD.encode(value).into_bytes());
        out.push(b64::STANDARD_NO_PAD.encode(value).into_bytes());
        out.push(b64::URL_SAFE.encode(value).into_bytes());
        out.push(b64::URL_SAFE_NO_PAD.encode(value).into_bytes());
        out.push(hex(value, false));
        out.push(hex(value, true));
        out.push(url(value, b"-_.~"));
        out.push(url(value, b"-_.!~*'()"));
    }
    out
}

impl Masker {
    pub fn new<'a>(secrets: impl IntoIterator<Item = (&'a str, &'a Secret)>) -> Self {
        let mut needles: Vec<(Zeroizing<Vec<u8>>, Vec<u8>)> = Vec::new();
        for (name, value) in secrets {
            if value.expose().len() < MIN_VALUE {
                continue;
            }
            for form in forms(value.expose()) {
                if !needles.iter().any(|(n, _)| **n == form) {
                    needles.push((
                        Zeroizing::new(form),
                        format!("[secret:{name}]").into_bytes(),
                    ));
                }
            }
        }
        needles.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
        Self {
            needles,
            held: Zeroizing::default(),
        }
    }

    /// Masks what can be decided now. The end of the text stays back while it could be the start of a value.
    pub fn push(&mut self, more: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(more);
        let mut out = Vec::with_capacity(self.held.len());
        let mut at = 0;
        'text: while at < self.held.len() {
            let rest = &self.held[at..];
            for (needle, instead) in &self.needles {
                if rest.starts_with(needle) {
                    out.extend_from_slice(instead);
                    at += needle.len();
                    continue 'text;
                }
                // A longer form may still complete here, so nothing shorter is decided yet.
                if needle.starts_with(rest) {
                    break 'text;
                }
            }
            out.push(rest[0]);
            at += 1;
        }
        let kept = Zeroizing::new(self.held[at..].to_vec());
        self.held = kept;
        out
    }

    /// The text held back, once nothing more comes.
    pub fn finish(&mut self) -> Vec<u8> {
        let held = std::mem::take(&mut self.held);
        let mut out = Vec::new();
        let mut at = 0;
        // Nothing can complete any more: shorter forms inside the rest are masked now.
        'text: while at < held.len() {
            for (needle, instead) in &self.needles {
                if held[at..].starts_with(needle) {
                    out.extend_from_slice(instead);
                    at += needle.len();
                    continue 'text;
                }
            }
            out.push(held[at]);
            at += 1;
        }
        out
    }

    pub fn whole(&mut self, text: &[u8]) -> Vec<u8> {
        let mut out = self.push(text);
        out.extend(self.finish());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn s(v: &str) -> Secret {
        Secret::new(v.as_bytes().to_vec())
    }

    #[test]
    fn every_form_goes() {
        let v = s("p@ss/w0rd+\"x\"");
        for form in forms(v.expose()) {
            let text = [b"a ".as_slice(), &form, b" b"].concat();
            assert_eq!(
                Masker::new([("K", &v)]).whole(&text),
                b"a [secret:K] b",
                "{}",
                String::from_utf8_lossy(&form)
            );
        }
    }

    #[test]
    fn json_encoders_that_escape_more_are_masked() {
        let v = s("pa/ss\"w\u{f6}rd\u{1f512}\r\u{8}");
        for text in [
            // PHP: slashes escaped.
            "pa\\/ss\\\"w\u{f6}rd\u{1f512}\\r\\b",
            // Python with ensure_ascii: non-ASCII as \u escapes, the astral one as a surrogate pair.
            "pa/ss\\\"w\\u00f6rd\\ud83d\\udd12\\r\\b",
            // Both at once.
            "pa\\/ss\\\"w\\u00f6rd\\ud83d\\udd12\\r\\b",
        ] {
            assert_eq!(
                Masker::new([("K", &v)]).whole(format!("x {text} y").as_bytes()),
                b"x [secret:K] y",
                "{text}"
            );
        }
    }

    #[test]
    fn the_longer_value_wins_and_the_shorter_is_still_found() {
        let (long, short) = (s("token-12345678"), s("token-"));
        let mut m = Masker::new([("S", &short), ("L", &long)]);
        assert_eq!(
            m.whole(b"token-12345678 token-1234"),
            b"[secret:L] [secret:S]1234"
        );
    }

    #[test]
    fn output_without_a_value_is_not_held_back() {
        let v = s("secretvalue");
        assert_eq!(Masker::new([("K", &v)]).push(b"ready> "), b"ready> ");
    }

    #[test]
    fn a_very_short_value_is_left_alone() {
        let v = s("abc");
        assert_eq!(Masker::new([("K", &v)]).whole(b"abcabc"), b"abcabc");
    }

    proptest! {
        #[test]
        fn pieces_give_the_same_as_the_whole(text in "[ab]{0,60}", cuts in proptest::collection::vec(0usize..60, 0..6)) {
            let (one, two) = (s("abab"), s("ababbab"));
            let mut whole = Masker::new([("A", &one), ("B", &two)]);
            let expected = whole.whole(text.as_bytes());
            let mut m = Masker::new([("A", &one), ("B", &two)]);
            let mut cuts: Vec<usize> = cuts.into_iter().map(|c| c.min(text.len())).collect();
            cuts.extend([0, text.len()]);
            cuts.sort_unstable();
            let mut got = Vec::new();
            for w in cuts.windows(2) {
                got.extend(m.push(&text.as_bytes()[w[0]..w[1]]));
            }
            got.extend(m.finish());
            prop_assert_eq!(&got, &expected);
            prop_assert!(!got.windows(4).any(|w| w == b"abab"));
        }
    }
}

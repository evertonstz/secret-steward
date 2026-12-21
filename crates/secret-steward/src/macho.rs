//! Whether a signed program is the one that was given to be signed.
//!
//! Signing works on a file in a folder that every program of the user can write: a program swapped in there would get the
//! user's signature. So the signed bytes are compared in memory with the ones that were read before.
//!
//! Ours (D102): `goblin` and `object` find the same load commands, but `goblin` accepts a command of size 0 and `object` a
//! header that claims 100,000 commands; what may differ after signing is our own rule (tried 2026-12-21).

const MAGIC: u32 = 0xfeed_facf;
const HEADER: usize = 32;
const SEGMENT: u32 = 0x19;
const CODE_SIGNATURE: u32 = 0x1d;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let bytes = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn size_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32_at(b, at)?).ok()
}

struct Program<'a> {
    /// The header without the number and size of its commands.
    head: (&'a [u8], &'a [u8]),
    /// The load commands without the signature's, and without the two sizes that signing changes.
    commands: Vec<Vec<u8>>,
    /// Where the commands end and the program's own bytes begin, and where those end.
    body: std::ops::Range<usize>,
}

fn read(b: &[u8]) -> Option<Program<'_>> {
    if u32_at(b, 0)? != MAGIC {
        return None;
    }
    let start = HEADER.checked_add(size_at(b, 20)?)?;
    let (mut at, mut end, mut commands) = (HEADER, b.len(), Vec::new());
    for _ in 0..u32_at(b, 16)? {
        let (kind, size) = (u32_at(b, at)?, size_at(b, at + 4)?);
        let next = at.checked_add(size)?;
        if size < 8 || next > start {
            return None;
        }
        let mut command = b.get(at..next)?.to_vec();
        if kind == CODE_SIGNATURE {
            end = size_at(b, at + 8)?;
        } else {
            if kind == SEGMENT && command.get(8..24)? == b"__LINKEDIT\0\0\0\0\0\0" {
                // Its size in memory and in the file: the signature is at its end.
                command.get_mut(32..40)?.fill(0);
                command.get_mut(48..56)?.fill(0);
            }
            commands.push(command);
        }
        at = next;
    }
    (at == start && start <= end && end <= b.len()).then_some(Program {
        head: (&b[..16], &b[24..HEADER]),
        commands,
        body: start..end,
    })
}

/// Whether `signed` is `original` with another signature and nothing else. `false` for anything that cannot be read.
pub fn is_same_program(original: &[u8], signed: &[u8]) -> bool {
    let (Some(a), Some(b)) = (read(original), read(signed)) else {
        return false;
    };
    // Where `original` had no signature, its command takes room that was empty, and the body is filled up to 16 bytes.
    let start = a.body.start.max(b.body.start);
    let (Some(x), Some(y)) = (
        original.get(start..a.body.end),
        signed.get(start..b.body.end),
    ) else {
        return false;
    };
    let Some((same, rest)) = y.split_at_checked(x.len()) else {
        return false;
    };
    a.head == b.head
        && a.commands == b.commands
        && x == same
        && rest.len() < 16
        && rest.iter().all(|b| *b == 0)
}

#[cfg(test)]
#[cfg(target_os = "macos")]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    /// This test program, signed again without any key.
    fn signed(original: &[u8]) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("program");
        fs::write(&file, original).unwrap();
        let done = Command::new("/usr/bin/codesign")
            .args(["--force", "--options", "runtime", "--identifier", "made.up"])
            .args(["--sign", "-"])
            .arg(&file)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        fs::read(&file).unwrap()
    }

    #[test]
    fn only_the_signature_may_differ() {
        let original = fs::read(std::env::current_exe().unwrap()).unwrap();
        let mut signed = signed(&original);
        assert_ne!(original, signed);
        assert!(is_same_program(&original, &signed));
        let body = read(&signed).unwrap().body;
        for at in [
            4,
            40,
            body.start,
            body.start.midpoint(body.end),
            body.end - 1,
        ] {
            signed[at] ^= 1;
            assert!(!is_same_program(&original, &signed), "a change at {at}");
            signed[at] ^= 1;
        }
        assert!(is_same_program(&original, &signed));
    }

    #[test]
    fn what_cannot_be_read_is_not_the_same() {
        let original = fs::read(std::env::current_exe().unwrap()).unwrap();
        for bad in [
            &original[..0],
            &original[..20],
            &original[..4000],
            b"#!/bin/sh\n",
        ] {
            assert!(!is_same_program(&original, bad));
            assert!(!is_same_program(bad, bad) || bad.len() > 4000);
        }
        let other = fs::read("/usr/bin/true").unwrap();
        assert!(!is_same_program(&original, &other));
    }
}

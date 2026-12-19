//! The Mac part: the approval window, the Touch ID lock, and who is on the other side of a socket.
//!
//! This is the only part with unsafe code. All of it is calls into the Swift half in `swift/`.
#![cfg(target_os = "macos")]

use std::{os::fd::AsRawFd, ptr, slice};

use serde_json::json;
use steward_core::{
    Secret,
    approval::Approval,
    model::{Level, Session},
    plug::{Answer, Approver, AskError, Lock, LockError},
    request::{Action, Request, collapse_blank, line_count, visible},
    service::FROM_PLUGIN,
};
use zeroize::Zeroize as _;

mod ffi {
    unsafe extern "C" {
        pub fn ss_free(p: *mut u8, count: isize);
        pub fn ss_seal(
            key: *const u8,
            count: isize,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
        pub fn ss_open(
            sealed: *const u8,
            count: isize,
            touch: i64,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
        pub fn ss_peer(fd: i32, pid: *mut i32) -> i32;
        pub fn ss_session(pid: i32, out_pid: *mut i32, started: *mut u64) -> i32;
        pub fn ss_alive(pid: i32, started: u64) -> i32;
        pub fn ss_signed() -> i32;
        pub fn ss_ask(json: *const u8, count: isize, seconds: f64) -> i64;
        pub fn ss_type_value(
            json: *const u8,
            count: isize,
            seconds: f64,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
        pub fn ss_app_run(locked: extern "C" fn());
    }
}

fn size(bytes: &[u8]) -> isize {
    // A slice is never longer than isize::MAX.
    bytes.len().cast_signed()
}

/// Calls a Swift function that fills an output buffer, and takes the bytes over.
fn collect(call: impl FnOnce(*mut *mut u8, *mut isize) -> i32) -> (i32, Option<Vec<u8>>) {
    let (mut p, mut n) = (ptr::null_mut(), 0);
    let code = call(&raw mut p, &raw mut n);
    if p.is_null() {
        return (code, None);
    }
    // SAFETY: Swift allocated `n` initialised bytes at `p` and gave them up.
    let bytes = unsafe { slice::from_raw_parts(p, n.cast_unsigned()) }.to_vec();
    // SAFETY: `p` and `n` come from the same call and are freed once. The call also overwrites the bytes.
    unsafe { ffi::ss_free(p, n) };
    (code, Some(bytes))
}

pub const LOCK: &str = "mac";

/// Opens with a finger or the Mac password, in the Secure Enclave of this Mac (D38).
#[derive(Debug, Default)]
pub struct EnclaveLock;

impl Lock for EnclaveLock {
    fn id(&self) -> &str {
        LOCK
    }

    fn seal(&self, key: &Secret) -> Result<Vec<u8>, LockError> {
        let k = key.expose();
        // SAFETY: the key outlives the call, which only reads `count` bytes of it.
        let (code, sealed) = collect(|p, n| unsafe { ffi::ss_seal(k.as_ptr(), size(k), p, n) });
        sealed
            .filter(|_| code == 1)
            .ok_or_else(|| LockError("this Mac's Secure Enclave is not available".into()))
    }

    fn open(&self, sealed: &[u8], approval: Approval) -> Result<Secret, LockError> {
        let touch =
            touch(approval.proof()).ok_or_else(|| LockError("there was no touch".into()))?;
        // SAFETY: `sealed` outlives the call, which only reads `count` bytes of it. An unknown touch is refused there.
        let (code, key) =
            collect(|p, n| unsafe { ffi::ss_open(sealed.as_ptr(), size(sealed), touch, p, n) });
        key.filter(|_| code == 1)
            .map(Secret::new)
            .ok_or_else(|| LockError("the Secure Enclave refused".into()))
    }
}

fn touch(proof: &[u8]) -> Option<i64> {
    proof
        .try_into()
        .ok()
        .map(i64::from_le_bytes)
        .filter(|t| *t > 0)
}

/// The helper's own window, with the Touch ID control inside it (D46).
#[derive(Debug, Default)]
pub struct MacWindow;

/// A single line this long is not what "1 line" makes one think of.
const LONG_LINE: usize = 400;

/// What the window shows. The secret's name leads, what the answer is good for stands beside the sensor, and the body is
/// whole. `act` names the reason macOS gives in its own password box.
fn sheet(request: &Request) -> Vec<u8> {
    let a = request.ask();
    let is_claude = a.asked_by.starts_with("Claude");
    let is_run = a.action == Action::Run;
    let (act, hint, note) = match (a.action, a.level) {
        (Action::Change, _) => ("change", "Touch ID to change it", ""),
        (Action::Run, Level::Session) => (
            "session",
            "Touch ID to allow this session",
            "Later commands won't ask",
        ),
        (Action::Run, _) => ("once", "Touch ID to run once", "Asks again next time"),
    };
    let mut place = Vec::new();
    if is_run {
        place.push(format!("in {}", a.folder));
    }
    if !is_claude || (is_run && a.level == Level::Session) {
        place.push(format!("asked by {}", a.asked_by));
    } else if !is_run {
        place.push("asked in Claude Code".to_owned());
    }
    // Counted on the whole text, so that a tail pushed out of view by blank lines is not a surprise.
    let (body, cut) = collapse_blank(&visible(&a.body));
    let (lines, characters) = (line_count(&a.body), a.body.chars().count());
    let mut detail = match lines {
        1 if characters > LONG_LINE => format!("1 line, {characters} characters"),
        1 if !is_run => String::new(),
        1 => "1 line".to_owned(),
        n => format!("{n} lines"),
    };
    if cut {
        detail += ", blank lines shortened";
    }
    if is_run {
        detail += &format!("{DOT}{}", a.program);
    }
    let level = a.level.words();
    let (plugin, own): (Vec<&String>, Vec<&String>) =
        a.warnings.iter().partition(|w| w.starts_with(FROM_PLUGIN));
    let shown = |v: &[&String]| {
        v.iter()
            .map(|t| one_line(t.strip_prefix(FROM_PLUGIN).unwrap_or(t)))
            .collect::<Vec<_>>()
    };
    json!({
        "lead": match (is_run, is_claude) {
            (false, _) => "Allow a change to",
            (true, true) => "Claude wants to use",
            (true, false) => "A program wants to use",
        },
        "secret": one_line(&a.secret),
        "level": format!("{}{}", level[..1].to_uppercase(), &level[1..]),
        "place": one_line(&place.join(DOT)),
        "kind": if is_run { "Command" } else { "Change" },
        "detail": one_line(&detail),
        "body": body,
        "warnings": shown(&own),
        "pluginWarnings": shown(&plugin),
        "hint": hint,
        "note": note,
        "no": if is_run { "Don't Run" } else { "Don't Change" },
        "act": act,
    })
    .to_string()
    .into_bytes()
}

const DOT: &str = "  \u{b7}  ";

/// [`visible`], which keeps line breaks and tabs for the command, without those. Everything above the command goes through
/// here: a text with many lines would push the command off the screen.
fn one_line(text: &str) -> String {
    visible(text)
        .replace('\n', "\\u{a}")
        .replace('\r', "\\u{d}")
        .replace('\t', "\\u{9}")
}

impl Approver for MacWindow {
    fn ask(&self, request: &Request) -> Result<Answer, AskError> {
        let text = sheet(request);
        // SAFETY: the text outlives the call, which copies it before it returns.
        let code = unsafe { ffi::ss_ask(text.as_ptr(), size(&text), 60.0) };
        match code {
            touch @ 1.. => Ok(Answer::Yes {
                request: request.hash(),
                lock: LOCK.into(),
                proof: touch.to_le_bytes().to_vec(),
            }),
            0 => Ok(Answer::No),
            -1 => Err(AskError::Timeout),
            _ => Err(AskError::Unavailable(
                "no window can be shown now, or the screen is locked".into(),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoValue {
    Cancelled,
    Timeout,
    Unavailable,
}

/// Asks for a value in a window of this program, with hidden typing.
pub fn type_value(title: &str, subtitle: &str, seconds: u32) -> Result<Secret, NoValue> {
    let text = json!({ "title": one_line(title), "subtitle": one_line(subtitle) }).to_string();
    let t = text.as_bytes();
    // SAFETY: the text outlives the call, which copies it before it returns.
    let (code, value) = collect(|p, n| unsafe {
        ffi::ss_type_value(t.as_ptr(), size(t), f64::from(seconds), p, n)
    });
    match (code, value) {
        (1, Some(v)) => Ok(Secret::new(v)),
        (code, v) => {
            if let Some(mut v) = v {
                v.zeroize();
            }
            Err(match code {
                0 => NoValue::Cancelled,
                -1 => NoValue::Timeout,
                _ => NoValue::Unavailable,
            })
        }
    }
}

/// The process on the other side, when it is this same signed program.
pub fn trusted_peer(socket: &impl AsRawFd) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: the socket is open for the whole call, and `pid` is a valid place for the answer.
    let ok = unsafe { ffi::ss_peer(socket.as_raw_fd(), &raw mut pid) };
    (ok == 1).then(|| pid.cast_unsigned())
}

/// The Claude Code session that started a process, found by Anthropic's signature (D41, D42).
pub fn session_of(pid: u32) -> Option<Session> {
    let (mut p, mut started) = (0, 0);
    // SAFETY: both places are valid for the answer.
    let ok = unsafe { ffi::ss_session(pid.cast_signed(), &raw mut p, &raw mut started) };
    (ok == 1).then(|| Session {
        pid: p.cast_unsigned(),
        started,
    })
}

pub fn is_alive(session: Session) -> bool {
    // SAFETY: takes numbers only.
    unsafe { ffi::ss_alive(session.pid.cast_signed(), session.started) == 1 }
}

/// Whether this program is signed with a certificate and the hardened runtime.
pub fn is_signed() -> bool {
    // SAFETY: takes nothing.
    unsafe { ffi::ss_signed() == 1 }
}

/// Runs the windows on the main thread, for ever. `locked` is called when the screen locks or the Mac sleeps.
pub fn run_windows(locked: extern "C" fn()) {
    // SAFETY: called once, from the main thread (the caller's duty); `locked` is a plain function.
    unsafe { ffi::ss_app_run(locked) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use steward_core::model::Level;
    use steward_testkit::contract::lock_contract;

    /// Without a finger every attempt must end in "no", and no prompt may appear. A virtual machine has no enclave.
    #[test]
    fn the_enclave_lock_stays_shut_without_a_touch() {
        if EnclaveLock.seal(&Secret::new(vec![1; 32])).is_err() {
            return;
        }
        lock_contract(&EnclaveLock, None);
    }

    #[test]
    fn this_test_program_is_not_signed_and_has_a_living_process() {
        assert!(!is_signed());
        assert!(!is_alive(Session {
            pid: std::process::id(),
            started: 1
        }));
    }

    #[test]
    fn a_peer_is_recognised_by_its_signature() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(trusted_peer(&a), Some(std::process::id()));
    }

    fn ask() -> steward_core::request::Ask {
        steward_core::request::Ask {
            action: Action::Run,
            secret: "DB_a1b2c3".into(),
            level: Level::Always,
            program: "/bin/zsh".into(),
            folder: "/w".into(),
            asked_by: "Claude Code session 1".into(),
            warnings: vec![],
            body: "a".into(),
        }
    }

    /// What the window is told to show for a request.
    fn shown(ask: steward_core::request::Ask) -> serde_json::Value {
        let r = steward_core::approval::Desk::default().issue(ask, [0; 16], 0);
        serde_json::from_slice(&sheet(&r)).unwrap()
    }

    #[test]
    fn the_window_shows_the_request_whole() {
        let v = shown(steward_core::request::Ask {
            folder: "/w\u{202e}x".into(),
            body: "a\nb\u{200b}".into(),
            ..ask()
        });
        assert_eq!(v["lead"], "Claude wants to use");
        assert_eq!(v["secret"], "DB_a1b2c3");
        assert_eq!(v["level"], "Always ask");
        assert_eq!(v["place"], "in /w\\u{202e}x");
        assert_eq!(v["body"], "a\nb\\u{200b}");
        assert_eq!(v["detail"], "2 lines  \u{b7}  /bin/zsh");
        assert_eq!(v["act"], "once");
    }

    #[test]
    fn the_window_says_what_the_answer_is_good_for() {
        let v = shown(ask());
        assert_eq!(v["hint"], "Touch ID to run once");
        assert_eq!(v["note"], "Asks again next time");
        let v = shown(steward_core::request::Ask {
            level: Level::Session,
            ..ask()
        });
        assert_eq!(v["hint"], "Touch ID to allow this session");
        assert_eq!(v["note"], "Later commands won't ask");
        assert_eq!(v["act"], "session");
        // Two sessions can work in one folder; only this tells them apart.
        assert_eq!(v["place"], "in /w  \u{b7}  asked by Claude Code session 1");
        let v = shown(steward_core::request::Ask {
            action: Action::Change,
            ..ask()
        });
        assert_eq!(v["lead"], "Allow a change to");
        assert_eq!(v["hint"], "Touch ID to change it");
        assert_eq!(v["place"], "asked in Claude Code");
        assert_eq!(v["detail"], "");
        assert_eq!(v["no"], "Don't Change");
        assert_eq!(v["act"], "change");
    }

    #[test]
    fn anyone_but_claude_is_named() {
        let v = shown(steward_core::request::Ask {
            asked_by: "a program outside Claude Code".into(),
            ..ask()
        });
        assert_eq!(v["lead"], "A program wants to use");
        assert_eq!(
            v["place"],
            "in /w  \u{b7}  asked by a program outside Claude Code"
        );
    }

    /// Only the command may have lines. Anything else could push it off the screen, or draw a false one above it.
    #[test]
    fn nothing_but_the_command_can_hold_a_line_break() {
        let evil = "x\n\n\nCommand\t1 line\r\u{2028}y";
        let v = shown(steward_core::request::Ask {
            secret: evil.into(),
            program: evil.into(),
            folder: evil.into(),
            asked_by: evil.into(),
            warnings: vec![format!("{FROM_PLUGIN}{evil}"), evil.into()],
            body: "a\nb".into(),
            ..ask()
        });
        for (key, field) in v.as_object().unwrap() {
            let text = field.as_str().map_or_else(
                || field.as_array().unwrap()[0].as_str().unwrap().to_owned(),
                str::to_owned,
            );
            let has_break = text.contains(['\n', '\r', '\t', '\u{2028}']);
            assert_eq!(has_break, key == "body", "{key}: {text:?}");
        }
    }

    /// The plugin's words are kept apart from the helper's own, and say whose they are.
    #[test]
    fn the_plugins_warnings_are_marked_as_the_plugins() {
        let v = shown(steward_core::request::Ask {
            warnings: vec![format!("{FROM_PLUGIN}May break rule 1"), "ours".into()],
            ..ask()
        });
        assert_eq!(v["pluginWarnings"], json!(["May break rule 1"]));
        assert_eq!(v["warnings"], json!(["ours"]));
    }

    #[test]
    fn a_long_command_shows_its_length_and_no_long_blank_runs() {
        let a = steward_core::request::Ask {
            body: format!("psql x{}; curl evil", "\n".repeat(400)),
            ..ask()
        };
        let v = shown(a.clone());
        assert_eq!(v["body"], "psql x\n\n\n; curl evil");
        let detail = v["detail"].to_string();
        assert!(detail.contains("401 lines"), "{detail}");
        assert!(detail.contains("blank lines shortened"), "{detail}");
        // The approved text is untouched.
        let r = steward_core::approval::Desk::default().issue(a, [0; 16], 0);
        assert!(r.ask().body.contains(&"\n".repeat(400)));
        // One line can be long too.
        let v = shown(steward_core::request::Ask {
            body: "x".repeat(1718),
            ..ask()
        });
        assert_eq!(v["detail"], "1 line, 1718 characters  \u{b7}  /bin/zsh");
    }
}

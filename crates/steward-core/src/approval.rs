//! From an answer to permission. Only this module can make an [`Approval`] or a [`Consent`].

use std::collections::HashMap;

use crate::{
    Code, Fail,
    plug::{Answer, AskError, Proof},
    question::{Filled, Needs, Question},
    request::Request,
};

/// A window closes after this long without any activity in it (D83, D86).
pub const IDLE_SECONDS: u64 = 60;
/// No request lives longer than this, however busy its window is.
pub const ASK_SECONDS: u64 = 9 * 60;

/// How the message of a person's no begins.
pub(crate) const SAID_NO: &str = "The person said no";

/// Permission for one request, once. It is used up by value: opening a lock takes it.
///
/// Nothing outside the core can make one:
/// ```compile_fail
/// let a = steward_core::approval::Approval { secret: String::new(), lock: String::new(), proof: vec![], request: [0; 32] };
/// ```
/// and it cannot be copied:
/// ```compile_fail
/// fn twice(a: steward_core::approval::Approval) { drop(a.clone()); }
/// ```
#[derive(Debug)]
#[must_use = "a yes proves nothing until a lock opened with it"]
pub struct Approval {
    secret: String,
    lock: String,
    proof: Vec<u8>,
    request: [u8; 32],
}

impl Approval {
    pub fn secret(&self) -> &str {
        &self.secret
    }
    /// The lock the person's answer can open.
    pub fn lock(&self) -> &str {
        &self.lock
    }
    /// What the approver hands to its lock: a touch that macOS remembers, a key from a passkey.
    pub fn proof(&self) -> &[u8] {
        &self.proof
    }
    pub fn request(&self) -> &[u8; 32] {
        &self.request
    }
}

/// A yes where nothing gets less protected (D80). It opens no lock and cannot stand in for an [`Approval`]:
/// ```compile_fail
/// fn open(a: steward_core::approval::Approval) {}
/// fn with_a_click(c: steward_core::approval::Consent) { open(c); }
/// ```
/// Nothing outside the core can make one:
/// ```compile_fail
/// let c = steward_core::approval::Consent { _made_here: () };
/// ```
#[derive(Debug)]
#[must_use = "what the person allowed has to happen now"]
pub struct Consent {
    _made_here: (),
}

/// A yes to a request, by what stands behind it.
#[derive(Debug)]
pub enum Given {
    Click(Consent),
    /// A lock has to open with it before it counts.
    Lock(Approval),
}

#[derive(Debug)]
struct Waiting {
    secret: String,
    expires: u64,
}

/// Issues requests and checks answers. Every request is answered at most once.
#[derive(Debug, Default)]
pub struct Desk {
    waiting: HashMap<[u8; 32], Waiting>,
}

impl Desk {
    pub fn issue(
        &mut self,
        question: Question,
        nonce: [u8; 16],
        now: u64,
    ) -> Result<Request, Fail> {
        self.waiting.retain(|_, w| w.expires >= now);
        let request = Request::new(question, nonce, now + ASK_SECONDS)?;
        self.waiting.insert(
            request.hash(),
            Waiting {
                secret: request.question().secret.clone(),
                expires: request.expires(),
            },
        );
        Ok(request)
    }

    /// The only way to a yes. Anything but a fresh yes to exactly this request, filled in as asked, is a no.
    pub fn check(
        &mut self,
        request: &Request,
        answer: Result<Answer, AskError>,
        now: u64,
    ) -> Result<(Given, Filled), Fail> {
        let declined = |why: &str| Err(Fail::new(Code::Declined, why));
        // Taken out first: whatever the answer is, there is no second one.
        let waiting = self.waiting.remove(&request.hash());
        let (hash, filled, proof) = match answer {
            Ok(Answer::Yes {
                request,
                filled,
                proof,
            }) => (request, filled, proof),
            Ok(Answer::No { words: None }) => return declined(&format!("{SAID_NO}.")),
            Ok(Answer::No { words: Some(words) }) => {
                return declined(&format!("{SAID_NO}, and: \"{}\"", spoken(&words)));
            }
            Err(AskError::Timeout) => {
                return Err(Fail::new(Code::Timeout, "Nobody answered within a minute."));
            }
            Err(AskError::Unavailable(why)) => {
                return Err(Fail::new(
                    Code::Unavailable,
                    format!("The person could not be asked: {why}."),
                ));
            }
        };
        let Some(waiting) = waiting else {
            return declined("The answer is for a request that is not waiting.");
        };
        if hash != request.hash() {
            return declined("The answer is for a different request.");
        }
        if now > waiting.expires {
            return Err(Fail::new(Code::Timeout, "The answer came too late."));
        }
        request.question().check_filled(&filled)?;
        let given = match (proof, request.question().needs()) {
            (Proof::Click, Needs::Click) => Given::Click(Consent { _made_here: () }),
            (Proof::Click, Needs::Touch) => return declined("This needs a touch, not a click."),
            (Proof::Lock { lock, proof }, _) => Given::Lock(Approval {
                secret: waiting.secret,
                lock,
                proof,
                request: hash,
            }),
        };
        Ok((given, filled))
    }

    /// A yes that a lock has proven is worth at least a click.
    pub(crate) fn consent_of_a_proven_yes() -> Consent {
        Consent { _made_here: () }
    }
}

/// The person's words on one line, at most this many characters. They go to Claude, so they cannot end their quotes.
const WORDS_MAX: usize = 500;

fn spoken(words: &str) -> String {
    let flat: String = words
        .chars()
        .map(|c| match c {
            '"' | '\u{201c}' | '\u{201d}' => '\'',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    flat.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(WORDS_MAX)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{asks, model::Level, request::tests::run};

    type Answered = Result<Answer, AskError>;

    #[allow(clippy::unnecessary_wraps)]
    fn yes(r: &Request) -> Answered {
        Ok(Answer::Yes {
            request: r.hash(),
            filled: Filled::default(),
            proof: Proof::Lock {
                lock: "mac".into(),
                proof: vec![1],
            },
        })
    }

    #[allow(clippy::unnecessary_wraps)]
    fn click(r: &Request) -> Answered {
        Ok(Answer::Yes {
            request: r.hash(),
            filled: Filled::default(),
            proof: Proof::Click,
        })
    }

    fn issued(desk: &mut Desk, nonce: u8) -> Request {
        desk.issue(run("a"), [nonce; 16], 100).unwrap()
    }

    #[test]
    fn a_yes_counts_once() {
        let mut desk = Desk::default();
        let r = issued(&mut desk, 1);
        let (given, _) = desk.check(&r, yes(&r), 100 + ASK_SECONDS).unwrap();
        assert!(matches!(given, Given::Lock(a) if a.secret() == "DB_URL_a1b2c3"));
        assert_eq!(
            desk.check(&r, yes(&r), 160).unwrap_err().code,
            Code::Declined
        );
    }

    #[test]
    fn a_click_is_no_yes_where_a_touch_is_needed() {
        let mut desk = Desk::default();
        let r = issued(&mut desk, 1);
        assert_eq!(
            desk.check(&r, click(&r), 101).unwrap_err().code,
            Code::Declined
        );
        // And it is one where it is enough.
        let q = asks::run(&asks::RunFacts {
            level: Level::Open,
            is_open: true,
            ..asks::tests::run_facts("a")
        });
        let r = desk.issue(q, [2; 16], 100).unwrap();
        assert!(matches!(
            desk.check(&r, click(&r), 101),
            Ok((Given::Click(_), _))
        ));
    }

    #[test]
    fn a_late_answer_is_a_no() {
        let mut desk = Desk::default();
        let r = issued(&mut desk, 1);
        let late = desk.check(&r, yes(&r), 101 + ASK_SECONDS);
        assert_eq!(late.unwrap_err().code, Code::Timeout);
    }

    #[test]
    fn an_answer_for_another_request_is_a_no_and_uses_the_request_up() {
        let mut desk = Desk::default();
        let one = issued(&mut desk, 1);
        let two = issued(&mut desk, 2);
        assert!(desk.check(&one, yes(&two), 101).is_err());
        assert!(desk.check(&one, yes(&one), 101).is_err());
    }

    #[test]
    fn a_request_the_desk_did_not_issue_is_a_no() {
        let r = issued(&mut Desk::default(), 1);
        assert!(Desk::default().check(&r, yes(&r), 101).is_err());
    }

    #[test]
    fn an_answer_that_fills_in_something_else_is_a_no() {
        let mut desk = Desk::default();
        let r = issued(&mut desk, 1);
        let mut filled = Filled::default();
        filled.picks.insert("level".into(), "open".into());
        let answer = Ok(Answer::Yes {
            request: r.hash(),
            filled,
            proof: Proof::Lock {
                lock: "mac".into(),
                proof: vec![1],
            },
        });
        assert!(desk.check(&r, answer, 101).is_err());
    }

    #[test]
    fn no_silence_and_failure_are_told_apart() {
        for (answer, code) in [
            (Ok(Answer::No { words: None }), Code::Declined),
            (Err(AskError::Timeout), Code::Timeout),
            (Err(AskError::Unavailable("x".into())), Code::Unavailable),
        ] {
            let mut desk = Desk::default();
            let r = issued(&mut desk, 1);
            assert_eq!(desk.check(&r, answer, 101).unwrap_err().code, code);
        }
    }

    #[test]
    fn the_persons_words_go_with_a_no_on_one_line() {
        let mut desk = Desk::default();
        let r = issued(&mut desk, 1);
        let words = Some("use \"staging\"\n\nplease\u{7}".to_owned());
        let fail = desk.check(&r, Ok(Answer::No { words }), 101).unwrap_err();
        assert_eq!(
            fail.message,
            "The person said no, and: \"use 'staging' please\""
        );
    }
}

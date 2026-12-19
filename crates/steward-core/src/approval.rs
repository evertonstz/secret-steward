//! From an answer to permission. Only this module can make an [`Approval`].

use std::collections::HashMap;

use crate::{
    Code, Fail,
    plug::{Answer, AskError},
    request::{Ask, Request},
};

/// How long a window waits (D48).
pub const ASK_SECONDS: u64 = 60;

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

/// Issues requests and checks answers. Every request is answered at most once.
#[derive(Debug, Default)]
pub struct Desk {
    waiting: HashMap<[u8; 32], (String, u64)>,
}

impl Desk {
    pub fn issue(&mut self, ask: Ask, nonce: [u8; 16], now: u64) -> Request {
        self.waiting.retain(|_, (_, expires)| *expires >= now);
        let request = Request::new(ask, nonce, now + ASK_SECONDS);
        self.waiting.insert(
            request.hash(),
            (request.ask().secret.clone(), request.expires()),
        );
        request
    }

    /// The only way to an [`Approval`]. Anything but a fresh yes to exactly this request is a no.
    pub fn check(
        &mut self,
        request: &Request,
        answer: Result<Answer, AskError>,
        now: u64,
    ) -> Result<Approval, Fail> {
        // Taken out first: whatever the answer is, there is no second one.
        let waiting = self.waiting.remove(&request.hash());
        let (hash, lock, proof) = match answer {
            Ok(Answer::Yes {
                request,
                lock,
                proof,
            }) => (request, lock, proof),
            Ok(Answer::No) => return Err(Fail::new(Code::Declined, "The person said no.")),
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
        let Some((secret, expires)) = waiting else {
            return Err(Fail::new(
                Code::Declined,
                "The answer is for a request that is not waiting.",
            ));
        };
        if hash != request.hash() {
            return Err(Fail::new(
                Code::Declined,
                "The answer is for a different request.",
            ));
        }
        if now > expires {
            return Err(Fail::new(Code::Timeout, "The answer came too late."));
        }
        Ok(Approval {
            secret,
            lock,
            proof,
            request: hash,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::tests::ask;

    #[allow(clippy::unnecessary_wraps)]
    fn yes(r: &Request) -> Result<Answer, AskError> {
        Ok(Answer::Yes {
            request: r.hash(),
            lock: "mac".into(),
            proof: vec![1],
        })
    }

    #[test]
    fn a_yes_counts_once() {
        let mut desk = Desk::default();
        let r = desk.issue(ask(), [1; 16], 100);
        assert_eq!(
            desk.check(&r, yes(&r), 160).unwrap().secret(),
            "DB_URL_a1b2c3"
        );
        assert_eq!(
            desk.check(&r, yes(&r), 160).unwrap_err().code,
            Code::Declined
        );
    }

    #[test]
    fn a_late_answer_is_a_no() {
        let mut desk = Desk::default();
        let r = desk.issue(ask(), [1; 16], 100);
        assert_eq!(
            desk.check(&r, yes(&r), 161).unwrap_err().code,
            Code::Timeout
        );
    }

    #[test]
    fn an_answer_for_another_request_is_a_no_and_uses_the_request_up() {
        let mut desk = Desk::default();
        let one = desk.issue(ask(), [1; 16], 100);
        let two = desk.issue(ask(), [2; 16], 100);
        assert!(desk.check(&one, yes(&two), 101).is_err());
        assert!(desk.check(&one, yes(&one), 101).is_err());
    }

    #[test]
    fn a_request_the_desk_did_not_issue_is_a_no() {
        let r = Desk::default().issue(ask(), [1; 16], 100);
        assert!(Desk::default().check(&r, yes(&r), 101).is_err());
    }

    #[test]
    fn no_silence_and_failure_are_told_apart() {
        for (answer, code) in [
            (Ok(Answer::No), Code::Declined),
            (Err(AskError::Timeout), Code::Timeout),
            (Err(AskError::Unavailable("x".into())), Code::Unavailable),
        ] {
            let mut desk = Desk::default();
            let r = desk.issue(ask(), [1; 16], 100);
            assert_eq!(desk.check(&r, answer, 101).unwrap_err().code, code);
        }
    }
}

//! Values of "once per session" secrets while they are open (D41, D42).

use std::{collections::HashMap, sync::Arc};

use crate::{Secret, model::Session};

/// A value nobody used for this long locks again.
pub const IDLE_SECONDS: u64 = 30 * 60;

#[derive(Debug, Default)]
pub struct OpenValues {
    values: HashMap<(Session, String), (Arc<Secret>, u64)>,
}

impl OpenValues {
    /// The value, if this session opened this secret and used it lately. Using it starts the 30 minutes again.
    pub fn take_out(&mut self, session: Session, name: &str, now: u64) -> Option<Arc<Secret>> {
        self.expire(now);
        let (value, used) = self.values.get_mut(&(session, name.to_owned()))?;
        *used = now;
        Some(Arc::clone(value))
    }

    pub fn put(&mut self, session: Session, name: &str, value: Arc<Secret>, now: u64) {
        self.values.insert((session, name.to_owned()), (value, now));
    }

    pub fn expire(&mut self, now: u64) {
        // A clock that went backwards also locks: the age is unknown.
        self.values
            .retain(|_, (_, used)| now.checked_sub(*used).is_some_and(|age| age < IDLE_SECONDS));
    }

    pub fn lock_all(&mut self) {
        self.values.clear();
    }

    pub fn lock_secret(&mut self, name: &str) {
        self.values.retain(|(_, n), _| n != name);
    }

    /// Keeps only the values of sessions that still run.
    pub fn keep_sessions(&mut self, alive: impl Fn(Session) -> bool) {
        self.values.retain(|(s, _), _| alive(*s));
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Session = Session {
        pid: 1,
        started: 10,
    };
    const REUSED: Session = Session {
        pid: 1,
        started: 11,
    };

    fn opened() -> OpenValues {
        let mut o = OpenValues::default();
        o.put(A, "X", Arc::new(Secret::new(b"v".to_vec())), 0);
        o
    }

    #[test]
    fn only_the_same_session_and_secret() {
        let mut o = opened();
        assert!(o.take_out(A, "X", 1).is_some());
        assert!(o.take_out(REUSED, "X", 1).is_none());
        assert!(o.take_out(A, "Y", 1).is_none());
    }

    #[test]
    fn use_starts_the_half_hour_again() {
        let mut o = opened();
        assert!(o.take_out(A, "X", IDLE_SECONDS - 1).is_some());
        assert!(o.take_out(A, "X", 2 * IDLE_SECONDS - 2).is_some());
        assert!(o.take_out(A, "X", 3 * IDLE_SECONDS).is_none());
    }

    #[test]
    fn a_clock_that_goes_back_locks() {
        let mut o = OpenValues::default();
        o.put(A, "X", Arc::new(Secret::new(b"v".to_vec())), 100);
        assert!(o.take_out(A, "X", 99).is_none());
    }

    #[test]
    fn screen_lock_and_session_end() {
        let mut o = opened();
        o.keep_sessions(|_| true);
        assert!(!o.is_empty());
        o.keep_sessions(|_| false);
        assert!(o.is_empty());
        let mut o = opened();
        o.lock_all();
        assert!(o.is_empty());
    }
}

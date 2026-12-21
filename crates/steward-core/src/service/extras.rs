//! The checkers and the log of commands: what belongs to no single secret.

use std::sync::Arc;

use super::{Service, Why, lock};
use crate::{
    Code, Fail, Secret, asks,
    log::{self, LogEntry},
    mask::Masker,
    model::{Checkers, CheckersView, Data, Key, OutsideChecker, Session},
    policy,
    question::Question,
    seal,
};

fn mask(values: &[(String, Arc<Secret>)], text: &str) -> String {
    let masked =
        Masker::new(values.iter().map(|(n, v)| (n.as_str(), v.as_ref()))).whole(text.as_bytes());
    String::from_utf8_lossy(&masked).into_owned()
}

impl Service {
    /// What the checks are set up with, Jev's key among it. For the helper itself, never for an answer.
    pub fn checkers(&self) -> Result<Checkers, Fail> {
        Ok(self.data()?.checkers)
    }

    /// `fingerprint`: that of a file now.
    pub fn checkers_view(
        &self,
        fingerprint: impl Fn(&str) -> Option<String>,
    ) -> Result<CheckersView, Fail> {
        Ok(self.data()?.checkers.view(fingerprint))
    }

    /// A touch for something that is about no secret: any lock of this Mac proves it.
    fn confirm_other(&self, question: Question) -> Result<crate::question::Filled, Fail> {
        let _one = self.turn();
        let (_, approval, filled) = self.ask_touch(question)?;
        self.prove_with_any("", approval)?;
        Ok(filled)
    }

    fn change_checkers(
        &self,
        change: impl FnOnce(&mut Checkers) -> Result<(), Fail>,
    ) -> Result<(), Fail> {
        self.change(|d| change(&mut d.checkers))
    }

    pub fn set_jev_key(&self) -> Result<(), Fail> {
        let has_one = self.checkers()?.jev_key.is_some();
        let value = self
            .confirm_other(asks::jev_key(has_one))?
            .value
            .ok_or_else(|| Fail::internal("The answer holds no key."))?;
        policy::check_value(value.expose())?;
        let key = std::str::from_utf8(value.expose())
            .ok()
            .map(str::trim)
            .filter(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_graphic()))
            .map(|k| Key(k.to_owned()))
            .ok_or_else(|| Fail::invalid("A key is letters, digits and signs without spaces."))?;
        self.change_checkers(|c| {
            c.jev_key = Some(key);
            Ok(())
        })
    }

    pub fn add_checker(&self, name: &str, path: &str) -> Result<(), Fail> {
        let name = name.trim();
        policy::check_checker(name, path)?;
        let is_free = |c: &Checkers| {
            if c.programs.len() >= policy::CHECKERS_MAX {
                return Err(Fail::invalid(format!(
                    "There are {} outside checkers already, the limit.",
                    policy::CHECKERS_MAX
                )));
            }
            if c.programs.iter().any(|p| p.name.eq_ignore_ascii_case(name)) {
                return Err(Fail::invalid(format!(
                    "There is a checker named {name} already."
                )));
            }
            Ok(())
        };
        is_free(&self.checkers()?)?;
        self.confirm_other(asks::add_checker(name, path))?;
        self.change_checkers(|c| {
            is_free(c)?;
            c.programs.push(OutsideChecker {
                name: name.to_owned(),
                path: path.to_owned(),
                trusted: None,
            });
            Ok(())
        })
    }

    /// Lets a checker clear commands too, as long as its file stays the same (D79, D88). `fingerprint` is that of the file
    /// now. False: this very file is trusted already, and nobody was asked.
    pub fn trust_checker(
        &self,
        name: &str,
        fingerprint: impl FnOnce(&str) -> Option<String>,
    ) -> Result<bool, Fail> {
        let OutsideChecker { path, trusted, .. } = self.outside(name)?;
        let found = fingerprint(&path)
            .ok_or_else(|| Fail::invalid(format!("The file of {name} cannot be read: {path}")))?;
        if trusted.as_ref() == Some(&found) {
            return Ok(false);
        }
        self.confirm_other(asks::trust_checker(name, &path))?;
        self.change_checkers(|c| {
            let p = c
                .programs
                .iter_mut()
                .find(|p| p.name == name && p.path == path)
                .ok_or_else(|| Fail::invalid("The checker changed meanwhile. Try again."))?;
            p.trusted = Some(found);
            Ok(())
        })?;
        Ok(true)
    }

    fn outside(&self, name: &str) -> Result<OutsideChecker, Fail> {
        self.checkers()?
            .programs
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| Fail::invalid(format!("There is no checker named {name}.")))
    }

    /// Removes an outside checker, or Jev's key with the name `jev`.
    pub fn remove_checker(&self, name: &str) -> Result<(), Fail> {
        let is_jev = name.eq_ignore_ascii_case(policy::JEV);
        if is_jev {
            if self.checkers()?.jev_key.is_none() {
                return Err(Fail::invalid("There is no key for Jev."));
            }
        } else {
            self.outside(name)?;
        }
        self.confirm_other(asks::remove_checker(if is_jev { "Jev" } else { name }))?;
        self.change_checkers(|c| {
            if is_jev {
                c.jev_key = None;
            } else {
                c.programs.retain(|p| p.name != name);
            }
            Ok(())
        })
    }

    /// Masks the values that can be opened without asking. `false`: one of the secrets is locked, so one of its values
    /// could still be there.
    pub fn mask_open(
        &self,
        names: &[String],
        text: &str,
        session: Option<Session>,
    ) -> Result<(String, bool), Fail> {
        let mut values = Vec::new();
        let mut is_whole = true;
        for name in names {
            match self.open_now(name, session)? {
                Some(value) => values.push((name.clone(), value)),
                None => is_whole = false,
            }
        }
        Ok((mask(&values, text), is_whole))
    }

    // ---- the log ----

    /// Writes a command down, with no value in it (D97). A log that cannot be written stops nobody's work: it protects
    /// nothing. `values`: those the command ran with. Without them a secret may be locked, and a value of it that was
    /// typed into the command cannot be found: then only our own words are kept. `is_same`: no value was replaced meanwhile.
    pub(super) fn record(
        &self,
        mut entry: LogEntry,
        why: Vec<Why>,
        session: Option<Session>,
        values: Option<&[(String, Arc<Secret>)]>,
        is_same: bool,
    ) {
        let hide = |text: &str| match values {
            Some(values) => Some(mask(values, text)),
            None => match self.mask_open(&entry.names, text, session) {
                Ok((text, true)) if is_same => Some(text),
                _ => None,
            },
        };
        let command = hide(&entry.command);
        entry.why = why
            .into_iter()
            .map(|w| hide(&w.full).unwrap_or(w.ours))
            .collect();
        entry.command = command.map_or_else(|| log::NOT_KEPT.to_owned(), |c| log::cut(&c));
        entry.at = self.now();
        let _one = lock(&self.logging);
        let _ = self.log_key().and_then(|key| {
            let mut entries = self.read_entries(&key);
            entries.push(entry);
            let from = entries.len().saturating_sub(log::ENTRIES_MAX);
            let bytes = serde_json::to_vec(&entries[from..])
                .map_err(|_| Fail::internal("The log could not be written."))?;
            let sealed = seal::seal_bytes(&key.0, &bytes, self.ports.random.as_ref())?;
            self.ports
                .log
                .write(&sealed)
                .map_err(|_| Fail::internal("The log could not be written."))
        });
    }

    /// The log's own key. It is in the store, which only this program can read; the log is a file anybody can copy.
    fn log_key(&self) -> Result<Key, Fail> {
        if let Some(key) = self.data()?.log_key {
            return Ok(key);
        }
        let new = seal::new_text_key(self.ports.random.as_ref())?;
        self.change(|d: &mut Data| Ok(d.log_key.get_or_insert(Key(new)).clone()))
    }

    /// A log that is gone or damaged starts again.
    fn read_entries(&self, key: &Key) -> Vec<LogEntry> {
        self.ports
            .log
            .read()
            .and_then(|sealed| seal::open_bytes(&key.0, &sealed).ok())
            .and_then(|bytes| serde_json::from_slice(bytes.expose()).ok())
            .unwrap_or_default()
    }

    /// The last commands, after a touch, and never for Claude (D99, D101).
    pub fn read_log(&self, session: Option<Session>) -> Result<Vec<LogEntry>, Fail> {
        if session.is_some() {
            return Err(Fail::new(
                Code::NotAllowed,
                "The log is for the person only. Run secret-steward log in a terminal outside Claude Code.",
            ));
        }
        let Some(key) = self.data()?.log_key else {
            return Ok(Vec::new());
        };
        self.confirm_other(asks::read_log(log::ENTRIES_MAX))?;
        Ok(self.read_entries(&key))
    }
}

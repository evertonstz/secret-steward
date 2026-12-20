//! The checkers and the log of commands: what belongs to no single secret.

use super::{Service, lock};
use crate::{
    Code, Fail, asks,
    log::{self, LogEntry},
    mask::Masker,
    model::{Checkers, CheckersView, Data, Key, OutsideChecker, Session},
    policy,
    question::Question,
    seal,
};

impl Service {
    /// What the checks are set up with, Jev's key among it. For the helper itself, never for an answer.
    pub fn checkers(&self) -> Result<Checkers, Fail> {
        Ok(self.data()?.checkers)
    }

    pub fn checkers_view(&self) -> Result<CheckersView, Fail> {
        Ok(self.data()?.checkers.view())
    }

    /// A touch for something that is about no secret: any lock of this Mac proves it.
    fn confirm_other(&self, question: Question) -> Result<crate::question::Filled, Fail> {
        let _one = self.turn();
        let (_, approval, filled) = self.ask_touch(question)?;
        let all: Vec<String> = self.locks().iter().map(|l| l.id().to_owned()).collect();
        seal::prove(
            "",
            &all,
            &self.locks(),
            self.ports.random.as_ref(),
            approval,
        )?;
        Ok(filled)
    }

    fn change_checkers(
        &self,
        change: impl FnOnce(&mut Checkers) -> Result<(), Fail>,
    ) -> Result<CheckersView, Fail> {
        self.change(|d| {
            change(&mut d.checkers)?;
            Ok(d.checkers.view())
        })
    }

    pub fn set_jev_key(&self) -> Result<CheckersView, Fail> {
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

    pub fn add_checker(&self, name: &str, path: &str) -> Result<CheckersView, Fail> {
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
    /// now.
    pub fn trust_checker(
        &self,
        name: &str,
        fingerprint: impl FnOnce(&str) -> Option<String>,
    ) -> Result<CheckersView, Fail> {
        let path = self.outside(name)?.path;
        let found = fingerprint(&path)
            .ok_or_else(|| Fail::invalid(format!("The file of {name} cannot be read: {path}")))?;
        self.confirm_other(asks::trust_checker(name, &path))?;
        self.change_checkers(|c| {
            let p = c
                .programs
                .iter_mut()
                .find(|p| p.name == name && p.path == path)
                .ok_or_else(|| Fail::invalid("The checker changed meanwhile. Try again."))?;
            p.trusted = Some(found);
            Ok(())
        })
    }

    fn outside(&self, name: &str) -> Result<OutsideChecker, Fail> {
        self.checkers()?
            .programs
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| Fail::invalid(format!("There is no checker named {name}.")))
    }

    /// Removes an outside checker, or Jev's key with the name `jev`.
    pub fn remove_checker(&self, name: &str) -> Result<CheckersView, Fail> {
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
        let masked = Masker::new(values.iter().map(|(n, v)| (n.as_str(), v.as_ref())))
            .whole(text.as_bytes());
        Ok((String::from_utf8_lossy(&masked).into_owned(), is_whole))
    }

    // ---- the log ----

    /// Writes a command down, with no value in it (D97). A log that cannot be written stops nobody's work: it protects
    /// nothing.
    pub(super) fn record(&self, mut entry: LogEntry, session: Option<Session>) {
        let Ok((command, _)) = self.mask_open(&entry.names, &entry.command, session) else {
            return;
        };
        entry.command = log::cut(&command);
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

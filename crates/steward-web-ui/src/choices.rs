//! What the person chose on a question, and their reply: plain data that the view hands to the state. A yes signs the
//! choices (`steward_wire::Choices`), so they are always complete: every pick and every list of ticks of the sheet,
//! ticks in the sheet's order.

use steward_wire::{Choices, Part};

/// What the sheet chose: a pick's `chosen`, and every tick on (the core ticks them all at first).
pub fn defaults(parts: &[Part]) -> Choices {
    let mut out = Choices::default();
    for part in parts {
        match part {
            Part::Pick { id, chosen, .. } => {
                out.picks.insert(id.clone(), chosen.clone());
            }
            Part::Ticks { id, choices, .. } => {
                out.ticks.insert(
                    id.clone(),
                    choices.iter().map(|c| c.value.clone()).collect(),
                );
            }
            Part::Words { .. } | Part::Value { .. } => {}
        }
    }
    out
}

/// Chooses `value` for the pick `id`, when the sheet offers it there.
pub fn pick(out: &mut Choices, parts: &[Part], id: &str, value: &str) {
    let offered = parts.iter().any(|p| {
        matches!(p, Part::Pick { id: i, choices, .. } if i == id && choices.iter().any(|c| c.value == value))
    });
    if offered {
        out.picks.insert(id.to_owned(), value.to_owned());
    }
}

/// Ticks or unticks `value`, keeping the sheet's order so the same choices always sign the same bytes.
pub fn tick(out: &mut Choices, parts: &[Part], id: &str, value: &str, on: bool) {
    let Some(Part::Ticks { choices, .. }) = parts
        .iter()
        .find(|p| matches!(p, Part::Ticks { id: i, .. } if i == id))
    else {
        return;
    };
    let now = out.ticks.entry(id.to_owned()).or_default();
    let was = std::mem::take(now);
    *now = choices
        .iter()
        .map(|c| &c.value)
        .filter(|v| if *v == value { on } else { was.contains(v) })
        .cloned()
        .collect();
}

/// One answer as the view gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub yes: bool,
    /// Words for Claude, with a no.
    pub words: Option<String>,
    /// With a yes only, complete.
    pub choices: Choices,
}

#[cfg(test)]
mod tests {
    use steward_wire::Choice;

    use super::*;

    fn choice(v: &str) -> Choice {
        Choice {
            value: v.into(),
            label: v.into(),
            note: String::new(),
        }
    }

    fn parts() -> Vec<Part> {
        vec![
            Part::Pick {
                id: "level".into(),
                label: String::new(),
                choices: vec![choice("open"), choice("always")],
                chosen: "always".into(),
            },
            Part::Ticks {
                id: "rules".into(),
                label: String::new(),
                choices: vec![choice("1"), choice("2"), choice("3")],
                claude: false,
            },
            Part::Words {
                label: String::new(),
            },
        ]
    }

    #[test]
    fn the_sheet_chooses_first_and_every_tick_starts_on() {
        let c = defaults(&parts());
        assert_eq!(c.picks.get("level").map(String::as_str), Some("always"));
        assert_eq!(
            c.ticks.get("rules"),
            Some(&vec!["1".to_owned(), "2".to_owned(), "3".to_owned()])
        );
    }

    #[test]
    fn choices_keep_the_sheets_order_and_take_nothing_it_does_not_offer() {
        let parts = parts();
        let mut c = defaults(&parts);
        tick(&mut c, &parts, "rules", "1", false);
        tick(&mut c, &parts, "rules", "1", true);
        tick(&mut c, &parts, "rules", "2", false);
        tick(&mut c, &parts, "rules", "9", true);
        tick(&mut c, &parts, "level", "open", true);
        assert_eq!(
            c.ticks.get("rules"),
            Some(&vec!["1".to_owned(), "3".to_owned()])
        );
        assert_eq!(c.ticks.len(), 1);
        pick(&mut c, &parts, "level", "nine");
        pick(&mut c, &parts, "rules", "1");
        assert_eq!(c.picks.get("level").map(String::as_str), Some("always"));
        assert_eq!(c.picks.len(), 1);
        pick(&mut c, &parts, "level", "open");
        assert_eq!(c.picks.get("level").map(String::as_str), Some("open"));
    }

    #[test]
    fn the_signed_json_has_sorted_keys_and_the_sheets_tick_order() {
        let parts = parts();
        let mut c = defaults(&parts);
        c.picks.insert("a".into(), "x".into());
        tick(&mut c, &parts, "rules", "2", false);
        assert_eq!(
            serde_json::to_string(&c).ok().as_deref(),
            Some(r#"{"picks":{"a":"x","level":"always"},"ticks":{"rules":["1","3"]}}"#)
        );
    }
}

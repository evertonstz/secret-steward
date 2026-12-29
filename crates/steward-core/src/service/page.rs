//! The localhost page's settings (D148, D149, D151): which place asks first, and the passkeys that may pair its tabs.
//! The page plug checks each pairing and each yes; what may pair is decided here, with the person.

use super::Service;
use crate::{
    Code, Fail,
    approval::Consent,
    asks,
    model::{PagePasskey, PageSettings, Place},
};

/// Enough for a phone and two computers, and a spare. More would be a list nobody reads.
pub const PAGE_PASSKEYS_MAX: usize = 8;
/// A credential id or a public key, base64url. Longer is not a passkey this page made.
const FIELD_MAX: usize = 512;

fn is_b64url(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= FIELD_MAX
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Service {
    pub fn page_settings(&self) -> Result<PageSettings, Fail> {
        Ok(self.data()?.page)
    }

    /// Adds a passkey that may pair the page's tabs, after a touch in a place that can give one (D149). The question shows
    /// a random code that the person types into the page (D154); `typed` says whether the page that sent this passkey
    /// typed it. A program that offers a key of its own at the same moment cannot know the code. The caller has checked
    /// that `public_key` is a key the page can verify; the core keeps it as text.
    pub fn add_page_passkey(
        &self,
        id: &str,
        public_key: &str,
        made: &str,
        typed: &dyn Fn(&str) -> bool,
    ) -> Result<(), Fail> {
        if !is_b64url(id) || !is_b64url(public_key) {
            return Err(Fail::invalid("That is not a passkey this page made."));
        }
        let is_free = |p: &PageSettings| {
            if p.passkeys.len() >= PAGE_PASSKEYS_MAX {
                return Err(Fail::invalid(format!(
                    "The page has {PAGE_PASSKEYS_MAX} passkeys already, the limit."
                )));
            }
            if p.passkeys.iter().any(|k| k.id == id) {
                return Err(Fail::invalid("This passkey was added already."));
            }
            Ok(())
        };
        let now = self.page_settings()?;
        is_free(&now)?;
        let mut bytes = [0u8; 4];
        self.ports
            .random
            .fill(&mut bytes)
            .map_err(|_| Fail::internal("No random bytes are available."))?;
        let code = format!(
            "{:02X}{:02X}-{:02X}{:02X}",
            bytes[0], bytes[1], bytes[2], bytes[3]
        );
        self.confirm_other(asks::add_page_passkey(made, &code, now.passkeys.len()))?;
        if !typed(&code) {
            return Err(Fail::new(
                Code::Declined,
                "The code typed on the page was not the one the Mac showed. Nothing was added.",
            ));
        }
        let added = self.now();
        self.change(|d| {
            is_free(&d.page)?;
            d.page.passkeys.push(PagePasskey {
                id: id.to_owned(),
                public_key: public_key.to_owned(),
                added,
            });
            Ok(())
        })
    }

    /// Removes every passkey of the page; a click is enough, as nothing gets less protected. False: there was none.
    pub fn remove_page_passkeys(&self) -> Result<bool, Fail> {
        let count = self.page_settings()?.passkeys.len();
        if count == 0 {
            return Ok(false);
        }
        {
            let _one = self.turn();
            let (Consent { .. }, _) = self.ask_click(asks::remove_page_passkeys(count))?;
        }
        // Without a passkey the page answers nothing, so questions are asked in the Mac window again.
        self.change(|d| {
            d.page.passkeys.clear();
            d.page.place = Place::Mac;
            Ok(())
        })?;
        Ok(true)
    }

    /// Chooses where questions are asked first (D148). False: it was so already, and nobody was asked.
    pub fn choose_place(&self, place: Place) -> Result<bool, Fail> {
        let now = self.page_settings()?;
        if now.place == place {
            return Ok(false);
        }
        match place {
            Place::Page => {
                if self.ports.page.is_none() {
                    return Err(Fail::invalid("This helper has no page."));
                }
                if now.passkeys.is_empty() {
                    return Err(Fail::invalid(
                        "Add a passkey for the page first: a tab answers only once a passkey paired it.",
                    ));
                }
                self.confirm_other(asks::choose_place(true))?;
            }
            Place::Mac => {
                let _one = self.turn();
                let (Consent { .. }, _) = self.ask_click(asks::choose_place(false))?;
            }
        }
        self.change(|d| {
            if place == Place::Page && d.page.passkeys.is_empty() {
                return Err(Fail::invalid(
                    "The page's passkeys were removed meanwhile. Add one again first.",
                ));
            }
            d.page.place = place;
            Ok(())
        })?;
        Ok(true)
    }
}

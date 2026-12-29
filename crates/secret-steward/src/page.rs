//! The localhost page (D148-D152), joined to the service: the passkeys that may pair its tabs live in the store, and only
//! the service adds one, after a touch at the Mac (D149). The page plug checks every pairing and every yes itself.

use std::sync::{Arc, OnceLock, Weak};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use steward_core::service::Service;
use steward_web::{PasskeyKey, Passkeys};

/// The service is made after the page (it needs the page among its places), so the page reaches it through this.
#[derive(Debug, Default)]
pub struct ServicePasskeys {
    service: OnceLock<Weak<Service>>,
}

impl ServicePasskeys {
    pub fn join(&self, service: &Arc<Service>) {
        let _ = self.service.set(Arc::downgrade(service));
    }

    fn service(&self) -> Option<Arc<Service>> {
        self.service.get()?.upgrade()
    }
}

impl Passkeys for ServicePasskeys {
    /// The ones the store holds. One that cannot be read is left out: it pairs nothing.
    fn list(&self) -> Vec<PasskeyKey> {
        let Some(settings) = self.service().and_then(|s| s.page_settings().ok()) else {
            return Vec::new();
        };
        settings
            .passkeys
            .iter()
            .filter_map(|k| {
                Some(PasskeyKey {
                    id: B64URL.decode(&k.id).ok()?,
                    spki: B64URL.decode(&k.public_key).ok()?,
                })
            })
            .collect()
    }

    fn add(
        &self,
        id: &str,
        public_key: &str,
        made: &str,
        typed: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        let service = self.service().ok_or("The helper is ending.")?;
        service
            .add_page_passkey(id, public_key, made, typed)
            .map_err(|f| f.message)
    }
}

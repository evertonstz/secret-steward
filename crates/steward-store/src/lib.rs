//! Where the secrets live: one item in the login Keychain that macOS opens only for the program that made it, which
//! is this one, signed with the user's own key (D37, D63).

#[cfg(any(target_os = "macos", test))]
use steward_core::{
    model::{Data, STORE_VERSION},
    plug::StoreError,
};

#[cfg(any(target_os = "macos", test))]
fn encode(data: &Data) -> Result<Vec<u8>, StoreError> {
    serde_json::to_vec(data).map_err(|e| StoreError(e.to_string()))
}

#[cfg(any(target_os = "macos", test))]
fn decode(bytes: &[u8]) -> Result<Data, StoreError> {
    let data: Data =
        serde_json::from_slice(bytes).map_err(|_| StoreError("its content is damaged".into()))?;
    if data.version > STORE_VERSION {
        return Err(StoreError("it was written by a newer version".into()));
    }
    Ok(data)
}

#[cfg(target_os = "macos")]
mod keychain {
    use security_framework::{
        item::{ItemClass, ItemSearchOptions, Limit},
        passwords::{get_generic_password, set_generic_password},
    };
    use steward_core::{
        model::Data,
        plug::{Store, StoreError},
    };

    pub const SERVICE: &str = "secret-steward";
    const ACCOUNT: &str = "store";
    const NOT_FOUND: i32 = -25300;

    #[derive(Debug, Default)]
    pub struct KeychainStore;

    /// Whether the item is there, from its attributes alone. The value is never asked for, so the item's access list
    /// does not apply and nothing is prompted. `Err`: the Keychain would not say.
    pub fn exists() -> Result<bool, StoreError> {
        match ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .account(ACCOUNT)
            .limit(Limit::Max(1))
            .load_attributes(true)
            .search()
        {
            Ok(found) => Ok(!found.is_empty()),
            Err(e) if e.code() == NOT_FOUND => Ok(false),
            Err(e) => Err(StoreError(format!("the Keychain answered {}", e.code()))),
        }
    }

    impl Store for KeychainStore {
        fn load(&self) -> Result<Data, StoreError> {
            match get_generic_password(SERVICE, ACCOUNT) {
                Ok(bytes) => super::decode(&bytes),
                Err(e) if e.code() == NOT_FOUND => Ok(Data::default()),
                // Refused, locked or anything else: never an empty store, or the next write would wipe it.
                Err(e) => Err(StoreError(format!("the Keychain answered {}", e.code()))),
            }
        }

        fn save(&self, data: &Data) -> Result<(), StoreError> {
            set_generic_password(SERVICE, ACCOUNT, &super::encode(data)?)
                .map_err(|e| StoreError(format!("the Keychain answered {}", e.code())))
        }
    }
}

#[cfg(target_os = "macos")]
pub use keychain::{KeychainStore, SERVICE, exists};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_reads_back() {
        let data = Data::default();
        assert_eq!(decode(&encode(&data).unwrap()).unwrap(), data);
    }

    #[test]
    fn damage_and_a_newer_version_are_errors() {
        assert!(decode(b"{").is_err());
        assert!(decode(br#"{"version":2,"secrets":[],"grants":[]}"#).is_err());
    }
}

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
    use std::path::{Path, PathBuf};

    use security_framework::{
        base::Error,
        item::{ItemClass, ItemSearchOptions, Limit},
        os::macos::keychain::SecKeychain,
    };
    use steward_core::{
        model::Data,
        plug::{Store, StoreError},
    };

    pub const SERVICE: &str = "secret-steward";
    const ACCOUNT: &str = "store";
    const NOT_FOUND: i32 = -25300;

    /// The item in one keychain file. Never the default keychain or the search list: the caller's `HOME` and any program
    /// of the user can point those at a keychain of their own, and the next value would be saved there.
    #[derive(Debug)]
    pub struct KeychainStore {
        file: PathBuf,
    }

    fn failed(e: Error) -> StoreError {
        StoreError(format!("the Keychain answered {}", e.code()))
    }

    impl KeychainStore {
        /// `home`: the folder the system's user database names, never `$HOME`.
        pub fn of_login(home: &Path) -> Self {
            Self::at(home.join("Library/Keychains/login.keychain-db"))
        }

        pub fn at(file: PathBuf) -> Self {
            Self { file }
        }

        fn keychain(&self) -> Result<SecKeychain, StoreError> {
            // macOS opens a file that is not there and finds nothing in it: that would look like an empty store.
            if !self.file.is_file() {
                return Err(StoreError("the login keychain is missing".into()));
            }
            SecKeychain::open(&self.file).map_err(failed)
        }

        /// Whether the item is there, from its attributes alone. The value is never asked for, so the item's access list
        /// does not apply and nothing is prompted. `Err`: the Keychain would not say.
        pub fn exists(&self) -> Result<bool, StoreError> {
            match ItemSearchOptions::new()
                .keychains(&[self.keychain()?])
                .class(ItemClass::generic_password())
                .service(SERVICE)
                .account(ACCOUNT)
                .limit(Limit::Max(1))
                .load_attributes(true)
                .search()
            {
                Ok(found) => Ok(!found.is_empty()),
                Err(e) if e.code() == NOT_FOUND => Ok(false),
                Err(e) => Err(failed(e)),
            }
        }
    }

    impl Store for KeychainStore {
        fn load(&self) -> Result<Data, StoreError> {
            match self.keychain()?.find_generic_password(SERVICE, ACCOUNT) {
                Ok((bytes, _)) => super::decode(&bytes),
                Err(e) if e.code() == NOT_FOUND => Ok(Data::default()),
                // Refused, locked or anything else: never an empty store, or the next write would wipe it.
                Err(e) => Err(failed(e)),
            }
        }

        fn save(&self, data: &Data) -> Result<(), StoreError> {
            self.keychain()?
                .set_generic_password(SERVICE, ACCOUNT, &super::encode(data)?)
                .map_err(failed)
        }
    }
}

#[cfg(target_os = "macos")]
pub use keychain::{KeychainStore, SERVICE};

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

    /// A keychain made for this test, with interaction off: nothing here can open a prompt.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_store_is_the_item_in_the_named_keychain() {
        use security_framework::os::macos::keychain::{CreateOptions, SecKeychain};
        use steward_core::{
            model::{Grant, GrantKind},
            plug::Store as _,
        };

        let _quiet = SecKeychain::disable_user_interaction().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("made-up.keychain-db");
        let store = KeychainStore::at(file.clone());
        assert!(
            store.load().is_err(),
            "a missing keychain is no empty store"
        );
        CreateOptions::new()
            .password("made-up")
            .create(&file)
            .unwrap();
        assert!(!store.exists().unwrap());
        assert_eq!(store.load().unwrap(), Data::default());
        let mut data = Data::default();
        data.grants.push(Grant {
            name: "MADE_UP_a1b2c3".into(),
            key: "/w".into(),
            kind: GrantKind::Path,
            at: 1,
        });
        store.save(&Data::default()).unwrap();
        store.save(&data).unwrap();
        assert!(store.exists().unwrap());
        assert_eq!(store.load().unwrap(), data);
    }
}

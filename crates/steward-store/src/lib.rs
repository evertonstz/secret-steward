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
        item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult},
        os::macos::keychain::SecKeychain,
    };
    use steward_core::{
        model::Data,
        plug::{Store, StoreError},
    };

    pub(crate) const SERVICE: &str = "secret-steward";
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

    fn add(keychain: &SecKeychain, bytes: &[u8]) -> Result<(), StoreError> {
        keychain
            .add_generic_password(SERVICE, ACCOUNT, bytes)
            .map_err(failed)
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
            let bytes = super::encode(data)?;
            let keychain = self.keychain()?;
            // Not the library's own "set": it reads the old value first, and macOS may ask the person about a read.
            let found = ItemSearchOptions::new()
                .keychains(std::slice::from_ref(&keychain))
                .class(ItemClass::generic_password())
                .service(SERVICE)
                .account(ACCOUNT)
                .limit(Limit::Max(1))
                .load_refs(true)
                .search();
            match found.as_deref() {
                Ok([SearchResult::Ref(Reference::KeychainItem(item))]) => {
                    item.clone().set_password(&bytes).map_err(failed)
                }
                Ok([]) => add(&keychain, &bytes),
                Err(e) if e.code() == NOT_FOUND => add(&keychain, &bytes),
                Ok(_) => Err(StoreError("the Keychain answered something else".into())),
                Err(e) => Err(StoreError(format!("the Keychain answered {}", e.code()))),
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use keychain::KeychainStore;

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
        let newer = format!(
            r#"{{"version":{},"secrets":[],"grants":[]}}"#,
            STORE_VERSION + 1
        );
        assert!(decode(newer.as_bytes()).is_err());
        let current = format!(r#"{{"version":{STORE_VERSION},"secrets":[],"grants":[]}}"#);
        assert!(decode(current.as_bytes()).is_ok());
    }

    /// Off for the whole test program, and never on again: tests run side by side, and the end of one would let macOS ask
    /// in the middle of another.
    #[cfg(target_os = "macos")]
    fn no_prompts() {
        use security_framework::os::macos::keychain::{KeychainUserInteractionLock, SecKeychain};
        static OFF: std::sync::Once = std::sync::Once::new();
        OFF.call_once(|| {
            let lock: KeychainUserInteractionLock =
                SecKeychain::disable_user_interaction().unwrap();
            std::mem::forget(lock);
        });
        assert!(!SecKeychain::user_interaction_allowed().unwrap());
    }

    /// A keychain made for this test.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_store_is_the_item_in_the_named_keychain() {
        use security_framework::os::macos::keychain::CreateOptions;
        use steward_core::{
            model::{Grant, GrantKind},
            plug::Store as _,
        };

        no_prompts();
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

    /// macOS asks the person before a program reads an item it may not read. Saving must not need that: it would open a
    /// Keychain box in the middle of a change. With interaction off, such a box is an error.
    #[cfg(target_os = "macos")]
    #[test]
    fn saving_reads_nothing() {
        use super::keychain::SERVICE;
        use security_framework::os::macos::keychain::CreateOptions;
        use steward_core::plug::Store as _;

        no_prompts();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("made-up.keychain-db");
        let _keychain = CreateOptions::new()
            .password("made-up")
            .create(&file)
            .unwrap();
        // The item of another program: this one may not read it.
        let made = std::process::Command::new("/usr/bin/security")
            .args(["add-generic-password", "-s", SERVICE, "-a", "store"])
            .args(["-w", "{}"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success());
        let store = KeychainStore::at(file);
        assert!(store.load().is_err(), "the test's item can be read");
        store.save(&Data::default()).unwrap();
    }
}

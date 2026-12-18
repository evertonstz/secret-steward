use std::fmt;

use zeroize::Zeroizing;

/// Secret bytes. It cannot be printed, cloned or serialised, and is overwritten when dropped.
///
/// ```compile_fail
/// let s = steward_core::Secret::new(b"x".to_vec());
/// let copy = s.clone();
/// ```
/// ```compile_fail
/// let s = steward_core::Secret::new(b"x".to_vec());
/// println!("{s}");
/// ```
/// ```compile_fail
/// let s = steward_core::Secret::new(b"x".to_vec());
/// serde_json::to_string(&s).unwrap();
/// ```
pub struct Secret(Zeroizing<Vec<u8>>);

impl Secret {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The bytes themselves. Every call site is a place to review.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

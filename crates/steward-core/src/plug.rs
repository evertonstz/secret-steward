//! The three plugs (D50) and the simple ports around them. Every plug passes the shared tests in `steward-testkit`.

use std::fmt::Debug;

use crate::{
    Secret,
    approval::Approval,
    model::Data,
    question::{Filled, Needs},
    request::Request,
};

/// What stands behind a yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// The person clicked in a place this very program checked: a window of its own, or a page tab whose signature over
    /// this request and its choices the page verified with a key that a passkey paired (D151). Nothing a transport
    /// carries may say this by itself: whoever carries a message could have made it up.
    Click,
    /// What the lock of this name opens with.
    Lock { lock: String, proof: Vec<u8> },
}

/// What the person answered. A yes names the hash of the exact text they saw.
#[derive(Debug)]
pub enum Answer {
    Yes {
        request: [u8; 32],
        filled: Filled,
        proof: Proof,
    },
    /// `words`: what the person wants Claude to know.
    No { words: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AskError {
    #[error("nobody answered in time")]
    Timeout,
    #[error("the person could not be asked: {0}")]
    Unavailable(String),
}

/// A place where questions are shown and answered (D81): the Mac window, later a phone or a page. It shows the request's
/// own text whole, or refuses it when it does not know a part. It gives up after [`crate::approval::IDLE_SECONDS`]
/// without activity, and by the request's end time.
pub trait Approver: Send + Sync + Debug {
    /// `more`: how many questions wait behind this one.
    fn ask(&self, request: &Request, more: usize) -> Result<Answer, AskError>;
    /// The strongest yes it can give. It is never offered a question that needs more.
    fn strongest(&self) -> Needs;
    /// Whether someone can see a question there now. A page no paired tab watches is not, and its question goes to the
    /// next place (D158). A window is always there.
    fn present(&self) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("nothing came back in time")]
    Timeout,
    #[error("the connection was lost: {0}")]
    Lost(String),
}

/// How bytes reach another device. Never trusted: it can lose a request, not approve one.
pub trait Transport: Send + Sync + Debug {
    fn exchange(
        &self,
        to: &DeviceId,
        message: &[u8],
        until: u64,
    ) -> Result<Vec<u8>, TransportError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct LockError(pub String);

/// What opens one secret. It opens only for an [`Approval`], which it uses up: the same proof opens nothing twice. A
/// proof that can come from another device must be bound to the request it was made for.
pub trait Lock: Send + Sync + Debug {
    /// Stored beside each key this lock sealed, so it never changes.
    fn id(&self) -> &str;
    /// Seals a value's key. Asks nobody.
    fn seal(&self, key: &Secret) -> Result<Vec<u8>, LockError>;
    fn open(&self, sealed: &[u8], approval: Approval) -> Result<Secret, LockError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StoreError(pub String);

pub trait Store: Send + Sync + Debug {
    /// An empty store when there is none yet. A store that cannot be read is an error, never an empty one.
    fn load(&self) -> Result<Data, StoreError>;
    fn save(&self, data: &Data) -> Result<(), StoreError>;
}

/// Where the sealed log lies. Losing it is no harm.
pub trait LogFile: Send + Sync + Debug {
    fn read(&self) -> Option<Vec<u8>>;
    fn write(&self, sealed: &[u8]) -> Result<(), StoreError>;
}

pub trait Clock: Send + Sync + Debug {
    /// Seconds since 1970.
    fn now(&self) -> u64;
}

pub trait Random: Send + Sync + Debug {
    /// Fills `out` with unpredictable bytes, or fails.
    fn fill(&self, out: &mut [u8]) -> Result<(), StoreError>;
}

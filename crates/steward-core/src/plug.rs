//! The three plugs (D50) and the simple ports around them. Every plug passes the shared tests in `steward-testkit`.

use std::fmt::Debug;

use crate::{Secret, approval::Approval, model::Data, request::Request};

/// An approver's answer. A yes names the hash of the exact text the person saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Yes {
        request: [u8; 32],
        lock: String,
        proof: Vec<u8>,
    },
    No,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AskError {
    #[error("nobody answered in time")]
    Timeout,
    #[error("the person could not be asked: {0}")]
    Unavailable(String),
}

/// Who asks the person. It shows the request's own text and returns by the request's end time.
pub trait Approver: Send + Sync + Debug {
    fn ask(&self, request: &Request) -> Result<Answer, AskError>;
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

pub trait Clock: Send + Sync + Debug {
    /// Seconds since 1970.
    fn now(&self) -> u64;
}

pub trait Random: Send + Sync + Debug {
    /// Fills `out` with unpredictable bytes, or fails.
    fn fill(&self, out: &mut [u8]) -> Result<(), StoreError>;
}

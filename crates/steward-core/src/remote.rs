//! Asking on another device. None ships in this release; this is the shape a transport plugs into (D50).

use std::{collections::BTreeMap, sync::Arc};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};

use crate::{
    plug::{Answer, Approver, AskError, DeviceId, Proof, Transport, TransportError},
    question::{Filled, Needs},
    request::Request,
};

/// What the device sends back.
#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub device: String,
    pub yes: bool,
    /// SHA-256, in base64, of the text the device showed.
    pub request: String,
    pub lock: String,
    /// Also for a question that needs only a click: a click that came over a wire is worth nothing by itself.
    pub proof: String,
    #[serde(default)]
    pub picks: BTreeMap<String, String>,
    #[serde(default)]
    pub ticks: BTreeMap<String, Vec<String>>,
}

/// An approver that shows the request on another device.
///
/// The transport is not trusted: a reply that does not name the expected device and the exact text is a "no", and a
/// forged yes opens nothing, because the lock needs a proof that only the device can make.
#[derive(Debug, Clone)]
pub struct RemoteApprover {
    device: DeviceId,
    transport: Arc<dyn Transport>,
}

impl RemoteApprover {
    pub fn new(device: DeviceId, transport: Arc<dyn Transport>) -> Self {
        Self { device, transport }
    }
}

impl Approver for RemoteApprover {
    fn ask(&self, request: &Request, _: usize) -> Result<Answer, AskError> {
        let bytes = self
            .transport
            .exchange(&self.device, request.text().as_bytes(), request.expires())
            .map_err(|e| match e {
                TransportError::Timeout => AskError::Timeout,
                TransportError::Lost(why) => AskError::Unavailable(why),
            })?;
        let unreadable = || AskError::Unavailable("the device's answer could not be read".into());
        let reply: Reply = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
        if !reply.yes || reply.device != self.device.0 {
            return Ok(Answer::No { words: None });
        }
        let request: [u8; 32] = B64
            .decode(&reply.request)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(unreadable)?;
        let proof = B64.decode(&reply.proof).map_err(|_| unreadable())?;
        Ok(Answer::Yes {
            request,
            // A value is typed on this Mac: none is taken from a device.
            filled: Filled {
                picks: reply.picks,
                ticks: reply.ticks,
                value: None,
            },
            proof: Proof::Lock {
                lock: reply.lock,
                proof,
            },
        })
    }

    fn strongest(&self) -> Needs {
        Needs::Touch
    }
}

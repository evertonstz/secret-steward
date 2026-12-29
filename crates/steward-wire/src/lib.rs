//! The messages every place shares (D145): the page now, a phone later, perhaps the Mac window. Versioned from the
//! start: a path starts with the version (`/v1/...`) and every message carries it.
//!
//! `Sheet` mirrors `steward_core::sheet::Sheet` field for field, for a place that reads it. `deny_unknown_fields` makes
//! a drift a refusal, never a silent gap: what a place leaves out could be what matters. A test reads every question
//! of the core with these types.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sheet {
    pub title: String,
    pub secret: String,
    pub level: String,
    pub asked_by: String,
    pub facts: Vec<Fact>,
    pub findings: Vec<Finding>,
    pub body: Option<String>,
    pub detail: String,
    pub parts: Vec<Part>,
    pub note: String,
    pub no: String,
    pub yes: String,
    pub needs: Needs,
    pub act: Act,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub label: String,
    pub text: String,
    #[serde(default)]
    pub claude: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Bad,
    Unsure,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub tone: Tone,
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "part", rename_all = "lowercase", deny_unknown_fields)]
pub enum Part {
    Pick {
        id: String,
        label: String,
        choices: Vec<Choice>,
        chosen: String,
    },
    Ticks {
        id: String,
        label: String,
        choices: Vec<Choice>,
        #[serde(default)]
        claude: bool,
    },
    Words {
        label: String,
    },
    Value {
        label: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    Click,
    Touch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Once,
    Session,
    Change,
    Other,
}

/// What a piece of a command is, for its colour (D70). Colours help to read and decide nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Program,
    Flag,
    Text,
    Variable,
    Operator,
    Comment,
    Secret,
}

/// Start and length in UTF-16 units of `Sheet::body`, the unit AppKit and browsers both count in. Later ones are drawn
/// over earlier ones. A place leaves out one that falls outside the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paint(pub usize, pub usize, pub Kind);

/// One question as a place gets it. `id` is the hex SHA-256 of the request text: an answer names it, so a yes counts for
/// this request and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asked {
    pub id: String,
    /// Seconds since the Unix epoch.
    pub expires: u64,
    pub sheet: Sheet,
    /// The colours of `sheet.body`, from the helper's one highlighter.
    pub colors: Vec<Paint>,
}

/// Why a question left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Gone {
    Answered,
    AnsweredElsewhere,
    Expired,
}

/// What the helper pushes to a place, one per server-sent event.
// Each is made once, written as JSON and dropped: the size of a variant costs nothing worth a `Box` in every match.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Event {
    /// The open questions when a place connects or reconnects.
    Hello {
        v: u32,
        questions: Vec<Asked>,
    },
    Asked {
        v: u32,
        question: Asked,
    },
    Gone {
        v: u32,
        id: String,
        why: Gone,
    },
    /// How many passkeys may pair a tab, when that changed.
    Passkeys {
        v: u32,
        count: u32,
    },
}

/// What the helper says to an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Taken {
    Taken,
    /// Expired, already answered, never asked, or not proved: it counts as no.
    Unknown,
    /// Needs more than this place can give.
    TooWeak,
}

/// What a yes chose. A tab signs it with the request hash; the helper checks the signature over what it received.
///
/// The signed bytes are [`YES_CONTEXT`], then the 32 bytes of the request hash, then `serde_json::to_vec` of this:
/// `{"picks":{..},"ticks":{..}}`, keys sorted (a `BTreeMap`), each list of ticks in the order the sheet lists its
/// choices. Both sides serialize this one type, so the bytes agree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choices {
    pub picks: BTreeMap<String, String>,
    pub ticks: BTreeMap<String, Vec<String>>,
}

/// What comes before the hash in the signed bytes of a yes.
pub const YES_CONTEXT: &[u8] = b"steward-yes/v1\0";

/// What a tab signs for a no with words: this, the 32 bytes of the request hash, and the words in UTF-8. Words reach
/// Claude as the person's, so only a paired tab may send them; a no without words needs no signature.
pub const NO_CONTEXT: &[u8] = b"steward-no/v1\0";

/// What a tab answers, `POST /v1/answers`. A no needs nothing but `id` and perhaps `words`. A yes counts only from a
/// paired tab, with `sig`, and carries every pick and every list of ticks of the sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageAnswer {
    pub v: u32,
    /// [`Asked::id`].
    pub id: String,
    pub yes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// base64url of the 64 bytes `r || s` (IEEE P1363, as WebCrypto gives it): ECDSA P-256 with SHA-256 over the
    /// signed bytes described at [`Choices`], by the tab's own key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub picks: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ticks: BTreeMap<String, Vec<String>>,
}

/// `POST /v1/passkey/start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasskeyStart {
    pub v: u32,
}

/// The answer to [`PasskeyStart`]: what `navigator.credentials.create` needs. Bytes are base64url.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasskeyChallenge {
    pub challenge: String,
    pub rp_id: String,
    pub user_id: String,
}

/// The code the Mac window showed, as the person typed it into the page, `POST /v1/passkey/code` (D154). It is sent while
/// the Mac's question about a new passkey waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasskeyCode {
    pub v: u32,
    /// The passkey this tab made, base64url: the code counts for that one only, not for another sent on the same link.
    pub cred_id: String,
    pub code: String,
}

/// A passkey the tab made, `POST /v1/passkey`. Bytes are base64url.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewPasskey {
    pub v: u32,
    pub cred_id: String,
    /// SubjectPublicKeyInfo, from `AuthenticatorAttestationResponse.getPublicKey()`.
    pub public_key: String,
    /// `clientDataJSON` as the browser gave it.
    pub client_data: String,
}

/// `POST /v1/pair/start`: the tab's own key, which its yeses will be signed with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairStart {
    pub v: u32,
    /// base64url of the raw P-256 public key, 65 bytes, uncompressed.
    pub tab_key: String,
}

/// The answer to [`PairStart`]: what `navigator.credentials.get` needs. Bytes are base64url.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairChallenge {
    pub challenge: String,
    pub rp_id: String,
    /// The passkeys that may pair, for `allowCredentials`.
    pub cred_ids: Vec<String>,
}

/// The passkey's assertion, `POST /v1/pair`. Bytes are base64url, as the browser gave them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pair {
    pub v: u32,
    pub cred_id: String,
    pub authenticator_data: String,
    pub client_data: String,
    /// DER, as WebAuthn gives it.
    pub signature: String,
}

/// `GET /v1/pair/state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairState {
    pub paired: bool,
    pub passkeys: usize,
}

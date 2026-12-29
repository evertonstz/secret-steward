//! The page's own words, all in one place. Everything a question says comes from the core's `Sheet`.

pub const CONNECTING: &str = "Connecting to the helper…";
pub const CONNECTED: &str = "Connected";
pub const RECONNECTING: &str = "Lost the helper, trying again…";
pub const NO_TOKEN: &str =
    "This page was opened without its key. Open it from the link the helper gives.";
pub const EMPTY: &str = "No questions. They appear here as soon as one is asked.";
pub const READ_FIRST: &str = "Scroll the command to its end first.";
pub const NEEDS_TOUCH: &str = "This one needs a touch: answer it at the Mac.";
pub const PAIR_FIRST: &str = "Pair this tab first: until then it can only say no.";
pub const WORDS: &str = "Tell Claude what to do instead";
pub const SEND_WORDS: &str = "Say no with these words";
pub const BACK: &str = "Back";
pub const LEFT: &str = "s left";
pub const BY_CLAUDE: &str = "Claude's words";
pub const VALUE_HERE_NEVER: &str = "A value is typed at the Mac only.";
pub const TAKEN_UNKNOWN: &str =
    "That question was already gone, or the yes was not proved. It counts as no.";
pub const TAKEN_WEAK: &str = "This page cannot give that yes.";
pub const FAILED: &str = "The answer did not reach the helper. It counts as no.";
pub const SIGN_FAILED: &str = "This tab could not sign the yes. Nothing was sent.";

// Pairing (D151, D152).
pub const PAIR_TITLE: &str = "This tab";
pub const PAIR_CHECKING: &str = "Asking the helper about passkeys…";
pub const PAIR_NOT_YET: &str =
    "Not paired. A yes from this tab counts only after a passkey vouches for it.";
pub const PAIR_BUTTON: &str = "Pair this tab with a passkey";
pub const PAIR_WAIT: &str = "Waiting for the passkey…";
pub const PAIRED: &str = "Paired. Its yes counts until the tab is closed or reloaded.";
pub const PAIR_FAILED: &str =
    "Pairing did not work: the browser stopped, or the helper did not accept the proof.";
pub const NO_PASSKEY: &str = "No passkey has been added for this page yet.";
pub const ADD_PASSKEY: &str = "Add a passkey for this page";
pub const APPROVE_AT_MAC: &str = "The Mac now shows a code. Type it here and add the passkey at the Mac, in either order, within a minute.";
pub const CODE_FIELD: &str = "Code from the Mac";
pub const SEND_CODE: &str = "Send the code";
pub const CODE_SENT: &str = "Code sent. Add the passkey at the Mac, if you did not yet.";
pub const PASSKEY_FAILED: &str = "No passkey was added: the browser made none, or stopped.";
pub const PASSKEY_REFUSED: &str = "No passkey was added: you said no at the Mac, or the code typed here was wrong or came over a minute late.";
pub const NO_TAB_KEY: &str =
    "This browser could not make the tab's key, so this tab can only say no.";
pub const TRY_AGAIN: &str = "Try again";

// What the browser's own passkey dialog shows: the page names them, so they live here too.
pub const PASSKEY_SITE_NAME: &str = "secret-steward";
pub const PASSKEY_USER_NAME: &str = "secret-steward";
pub const PASSKEY_DISPLAY_NAME: &str = "secret-steward page";
pub const CHALLENGE_STALE: &str =
    "That waited too long, so the page asked the helper again. Press the button once more.";
pub const UNPAIRED: &str = "This tab is no longer paired: its passkey was removed.";
pub const UNREADABLE: &str =
    "The helper sent something this page cannot read. Reload the page, or answer at the Mac.";

/// The page's name, at its top.
pub const BRAND: &str = "secret-steward";

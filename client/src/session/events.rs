//! The session's outbound contract: what a session tells its owner, and the
//! small value types those events carry.
//! `IrcSession` signals in `tui/internal/session/session.go`. Go delivers each callback
//! through a Handler; here the session queues `SessionEvent`s, and its owner
//! drains them with `Session::drain_events` once an entry point returns. That
//! keeps the session free of callbacks into the controller, so `session/` never
//! depends on `controller/` or `World` (the translator consumes these).
//! Status and transcript text is not built here. Classification of raw
//! `Inbound` and `Outbound` lines into Status entries lives in
//! `irc/statusentry`, and the translator turns `MessageReceived` into
//! transcript rows, exactly as the Go `StatusEntry` and translator do.

use std::collections::BTreeMap;
use std::rc::Rc;

use chrono::{DateTime, Utc};

use crate::irc::bouncer::BouncerNetwork;
use crate::irc::capability::IrcCapabilitySet;
use crate::irc::message::IrcMessage;

// The value types the session hands its owner now live in the portable core
// where the translator reads them. They are re-exported so `session::events::...`
// keeps its path for the session submodules and their tests.
pub use crate::irc::event::{HistoryKind, PendingInvite, Severity};
pub use crate::irc::translator::{HistoryBatch, HistoryTarget};

/// The connection state machine (`IrcSession::State`, `tui/internal/session/session.go`). `StsUpgrading`
/// is the plaintext socket closing for an STS upgrade (`stsflow.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    Idle,
    Connecting,
    StsUpgrading,
    CapLs,
    CapReq,
    Sasl,
    Registering,
    Registered,
    Closing,
    Reconnecting,
    Failed,
}

impl SessionState {
    /// The C++ enumerator name, for logs and tests.
    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Connecting => "Connecting",
            Self::StsUpgrading => "StsUpgrading",
            Self::CapLs => "CapLs",
            Self::CapReq => "CapReq",
            Self::Sasl => "Sasl",
            Self::Registering => "Registering",
            Self::Registered => "Registered",
            Self::Closing => "Closing",
            Self::Reconnecting => "Reconnecting",
            Self::Failed => "Failed",
        }
    }
}

/// Why a session failed (`IrcSession::ErrorKind`). The order is significant:
/// `Connection` keeps one retry-dedup bit per kind, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Protocol,
    Authentication,
    Tls,
    Network,
    Registration,
}

/// One event from a session. The owner drains them in order.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    /// The state machine moved.
    StateChanged {
        network_id: String,
        state: SessionState,
    },
    /// A failure, or a protocol error. `message` is presentable and redacted.
    ErrorOccurred {
        network_id: String,
        kind: ErrorKind,
        message: String,
    },
    /// Welcome (001) arrived and the session is registered.
    Registered { network_id: String },
    /// A reconnect was scheduled `delay_ms` from now; `attempt` counts from 1.
    ReconnectScheduled {
        network_id: String,
        delay_ms: u64,
        attempt: u32,
    },
    /// An inbound line, before any state change it causes. The Status recorder
    /// classifies it. `request_label` is the labeled-response correlation, or
    /// empty; `nick` and `channel_types` are the session's values at receipt.
    Inbound {
        network_id: String,
        message: IrcMessage,
        request_label: String,
        nick: String,
        channel_types: String,
        at: DateTime<Utc>,
    },
    /// An outbound line as written, CRLF included. The Status recorder masks
    /// secrets (`secretpolicy`) before anything is shown. The bytes are shared
    /// with the write that carries them.
    Outbound {
        network_id: String,
        line: Rc<[u8]>,
        channel_types: String,
        at: DateTime<Utc>,
    },
    /// A note the session raises itself, for example that NickServ IDENTIFY goes
    /// out in clear text. `kind` names the note (`identify`).
    Lifecycle {
        network_id: String,
        severity: Severity,
        kind: &'static str,
        text: String,
        at: DateTime<Utc>,
    },
    /// An inbound message that survived the ignore filter, for the translator.
    MessageReceived {
        network_id: String,
        message: IrcMessage,
    },
    /// A completed history or playback batch.
    HistoryBatchReceived {
        network_id: String,
        batch: HistoryBatch,
    },
    /// A CHATHISTORY request ended without a batch. `failed` is true on FAIL
    /// `before` is true when the request was `CHATHISTORY BEFORE`.
    ChatHistoryRequestFinished {
        network_id: String,
        target: String,
        failed: bool,
        before: bool,
    },
    /// `FAIL CHATHISTORY`. `subcommand` is `TARGETS` or `AFTER`; `target` is
    /// empty for TARGETS.
    ChatHistoryFailed {
        network_id: String,
        subcommand: &'static str,
        target: String,
    },
    /// The acknowledged capabilities changed.
    CapabilitiesChanged {
        network_id: String,
        capabilities: IrcCapabilitySet,
    },
    /// A labeled request ended, by response, failure or timeout.
    RequestLabelFinished { network_id: String, label: String },
    /// The autojoin list or its keys changed. The owner persists the new value.
    AutojoinChannelsChanged {
        network_id: String,
        channels: Vec<String>,
        keys: BTreeMap<String, String>,
    },
    /// The whole list of networks the login offers, from a connection bound to none of them.
    /// Sent for a full listing and for every later change, never because a connection ended.
    BouncerNetworksChanged {
        network_id: String,
        networks: Vec<BouncerNetwork>,
    },
    /// The bouncer answered `Session::edit_bouncer`: the network's id, or why the change failed.
    BouncerEditFinished {
        network_id: String,
        outcome: Result<String, String>,
    },
    /// A MARKREAD or READ line. `marker` is `None` for `*` or a bare target.
    ReadMarkerReceived {
        network_id: String,
        target: String,
        marker: Option<DateTime<Utc>>,
    },
}

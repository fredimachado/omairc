//! The JSON lines between the window and a script's process, and the limits both sides use.
//! The child applies the limits to give the script a clear error. The window applies them
//! again, because it does not trust the child.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::permission::Access;

/// The largest script file.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
/// The longest line either side accepts. A source at its limit still fits once escaped.
pub const MAX_LINE_BYTES: usize = 512 * 1024;
/// The most actions one call may ask for.
pub const MAX_ACTIONS: usize = 20;
/// The longest text a script may send or show. It fits one IRC line.
pub const MAX_TEXT_BYTES: usize = 400;
/// The most variables a script may keep, and the longest name or text value of one.
pub const MAX_VARS: usize = 100;
pub const MAX_VAR_BYTES: usize = 1024;
/// The most all of a script's variables may take, written as JSON.
pub const MAX_VARS_BYTES: usize = 64 * 1024;
/// The most timers a script may hold, and the shortest and longest wait.
pub const MAX_TIMERS: usize = 10;
pub const TIMER_SECONDS: std::ops::RangeInclusive<i64> = 1..=86_400;

/// The longest web address a script may ask for.
pub const MAX_URL_BYTES: usize = 2048;
/// The longest function or timer name, nick, or mode parameter.
const MAX_WORD_BYTES: usize = 200;

/// Named values: an event's fields, or a script's variables.
pub type Fields = Map<String, Value>;

/// What the window tells a script's process.
#[derive(Debug, Serialize, Deserialize)]
pub enum ToScript {
    Load { source: String },
    Call { function: String, event: Fields, vars: Fields },
}

/// What a script's process answers. Each `ToScript` gets exactly one.
#[derive(Debug, Serialize, Deserialize)]
pub enum FromScript {
    Loaded { functions: Vec<String> },
    Refused { error: String },
    Done { actions: Vec<Action>, vars: Fields, error: Option<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SendKind {
    Say,
    Act,
    Notice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskKind {
    /// A line of text.
    Text,
    /// Yes or no.
    Confirm,
}

/// One thing a script asks the window to do. `function` is the script's own function that gets
/// the result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Everything that needs permission for a place. There is no other way to name one.
    At { network: String, target: String, deed: Deed },
    Echo { text: String },
    Timer { name: String, seconds: i64, function: String },
    StopTimer { name: String },
    WebGet { url: String, function: String },
    Ask { kind: AskKind, text: String, function: String },
}

/// What a script does in one conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deed {
    Send { kind: SendKind, text: String },
    Kick { nick: String, reason: String },
    Mode { modes: String, params: Vec<String> },
    Topic { text: String },
    Join,
    Part,
    Members { function: String },
}

impl Deed {
    pub fn access(&self) -> Access {
        match self {
            Self::Send { .. } => Access::Send,
            Self::Kick { .. } | Self::Mode { .. } | Self::Topic { .. } => Access::Moderate,
            Self::Join | Self::Part => Access::Join,
            Self::Members { .. } => Access::Read,
        }
    }

    fn problem(&self) -> Option<&'static str> {
        match self {
            Self::Send { text, .. } | Self::Topic { text } => text_problem(text),
            Self::Kick { nick, .. } if !is_word(nick) || nick.contains(',') => Some("that is not a nick"),
            Self::Kick { reason, .. } if reason.is_empty() => None,
            Self::Kick { reason, .. } => text_problem(reason),
            Self::Mode { modes, params } => {
                let letters = modes.strip_prefix(['+', '-']).unwrap_or_default();
                let known = !letters.is_empty() && letters.chars().all(|c| c.is_ascii_alphabetic() || c == '+' || c == '-');
                let short = modes.len() + params.iter().map(|param| param.len() + 1).sum::<usize>() <= MAX_TEXT_BYTES;
                (!known || !short || !params.iter().all(|param| is_word(param)))
                    .then_some("a mode is + or - and letters, then a word for each letter that needs one")
            }
            Self::Members { function } => name_problem(function),
            Self::Join | Self::Part => None,
        }
    }
}

impl Action {
    /// Why this action is refused, if it is. Both sides ask.
    pub fn problem(&self) -> Option<&'static str> {
        match self {
            Self::At { deed, .. } => deed.problem(),
            Self::Echo { text } => text_problem(text),
            Self::Timer { seconds, .. } if !TIMER_SECONDS.contains(seconds) => {
                Some("a timer waits 1 to 86400 whole seconds")
            }
            Self::Timer { name, function, .. } => name_problem(name).or_else(|| name_problem(function)),
            Self::StopTimer { .. } => None,
            Self::WebGet { url, .. } if url.len() > MAX_URL_BYTES => Some("the web address is too long"),
            Self::WebGet { function, .. } => name_problem(function),
            Self::Ask { text, function, .. } => text_problem(text).or_else(|| name_problem(function)),
        }
    }
}

/// One IRC parameter that is not the last: no space, and no leading colon.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_WORD_BYTES
        && !text.starts_with(':')
        && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

fn name_problem(name: &str) -> Option<&'static str> {
    (name.is_empty() || name.len() > MAX_WORD_BYTES).then_some("a name has 1 to 200 characters")
}

/// Why `text` cannot be sent or shown, if it cannot. A line break would start a second IRC
/// command, and `\x01` would make the line a CTCP request.
pub fn text_problem(text: &str) -> Option<&'static str> {
    if text.trim().is_empty() {
        Some("the text is empty")
    } else if text.len() > MAX_TEXT_BYTES {
        Some("the text is longer than 400 bytes")
    } else if text.contains(['\r', '\n', '\0', '\x01']) {
        Some("the text has a line break or control character")
    } else {
        None
    }
}

/// Whether `vars` is within the limits: few enough, short enough, and scalars only.
pub fn vars_fit(vars: &Fields) -> bool {
    vars.len() <= MAX_VARS
        && serde_json::to_vec(vars).is_ok_and(|json| json.len() <= MAX_VARS_BYTES)
        && vars.iter().all(|(name, value)| {
            name.len() <= MAX_VAR_BYTES
                && match value {
                    Value::String(text) => text.len() <= MAX_VAR_BYTES,
                    Value::Bool(_) | Value::Number(_) => true,
                    _ => false,
                }
        })
}

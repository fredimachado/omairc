//! What a script asks for in its header, and whether a place falls under it. The rules match
//! networks by id. A header names a network the way the sidebar does, and the name becomes an
//! id once, when the user allows the script: a bouncer picks its networks' names, so a name
//! matched later could be moved onto another network.

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::irc::casemapping::IrcCaseMapping;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Access {
    Read,
    Send,
    /// Kick, set modes and the topic.
    Moderate,
    /// Join and leave.
    Join,
}

impl std::fmt::Display for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Read => "read",
            Self::Send => "send to",
            Self::Moderate => "kick, ban, and set modes and the topic in",
            Self::Join => "join and leave",
        })
    }
}

/// Which conversations on a network a rule covers.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Scope {
    /// One channel or one nick.
    Named(String),
    /// Every channel. Never a direct message.
    Channels,
    /// Every direct message with a person.
    Directs,
}

/// One header line. `network` is a name in a request and an id in a grant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rule {
    On { access: Access, network: String, scope: Scope },
    /// `here`: the conversation where the user ran the script's command or menu entry.
    Here(Access),
    /// Entries in the right-click menus.
    Menu,
    /// Questions the script may show.
    Ask,
    /// Requests to this one host.
    Web(String),
    /// Every permission, everywhere. No header can ask for it: only the user gives it, with
    /// `/script dangerously-allow-all`.
    Everything,
}

impl std::fmt::Display for Rule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Rule::On { access, network, scope: Scope::Named(target) } => write!(f, "{access} {target} on {network}"),
            Rule::On { access, network, scope: Scope::Channels } => write!(f, "{access} every channel on {network}"),
            Rule::On { access, network, scope: Scope::Directs } => write!(f, "{access} direct messages on {network}"),
            Rule::Here(Access::Read) => write!(f, "see who is in the channel where you use it"),
            Rule::Here(access) => write!(f, "{access} the conversation where you use it"),
            Rule::Menu => write!(f, "add entries to the right-click menus"),
            Rule::Ask => write!(f, "ask you questions when you use it"),
            Rule::Web(host) => write!(f, "send web requests to {host}, which can carry anything it knows"),
            Rule::Everything => write!(f, "do everything, everywhere"),
        }
    }
}

/// Reads the permission lines above the first line of code. A line that starts with `// @` and is
/// not a valid rule is an error, so a typo is never silently ignored.
pub fn parse_header(source: &str) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    for line in source.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix("//") else {
            break;
        };
        let Some(tag) = comment.trim().strip_prefix('@') else {
            continue;
        };
        let rule = parse_rule(tag).ok_or_else(|| format!("cannot read the permission line: {line}"))?;
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    rules.sort();
    Ok(rules)
}

fn parse_rule(tag: &str) -> Option<Rule> {
    let (verb, place) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
    let place = place.trim();
    let access = match verb {
        "read" => Access::Read,
        "send" => Access::Send,
        "moderate" => Access::Moderate,
        "join" => Access::Join,
        "menu" if place.is_empty() => return Some(Rule::Menu),
        "ask" if place.is_empty() => return Some(Rule::Ask),
        // Only a plain host name reads back as itself.
        "web" => return web_host(&format!("https://{place}")).filter(|host| host == place).map(Rule::Web),
        _ => return None,
    };
    if place == "here" && access != Access::Join {
        return Some(Rule::Here(access));
    }
    let (network, target) = place.split_once('/')?;
    let scope = match target {
        "*" => Scope::Channels,
        "@direct" if matches!(access, Access::Read | Access::Send) => Scope::Directs,
        // `*` and `@` start nothing else, so a later form cannot change what a grant means.
        _ if target.is_empty()
            || target.starts_with(['*', '@'])
            || target.contains(|c: char| c == ',' || c.is_whitespace() || hides_text(c)) =>
        {
            return None
        }
        _ => Scope::Named(target.to_owned()),
    };
    if network.is_empty() || network.contains(hides_text) {
        return None;
    }
    Some(Rule::On { access, network: network.to_owned(), scope })
}

/// The host `url` asks, if it is one a script could be allowed: a public name over HTTPS, on the
/// usual port, with no user or password in it.
pub fn web_host(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let plain = url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none();
    match url.host()? {
        Host::Domain(name) if plain && name.contains('.') => {
            let usual = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
            usual.then(|| name.to_owned())
        }
        _ => None,
    }
}

/// Characters that could make the approval text read as something else: controls, zero-width
/// marks and direction overrides.
fn hides_text(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    Channel,
    Direct,
    /// The network itself, for events that belong to no conversation.
    Network,
}

/// Where an event happened, or where a script wants to send.
#[derive(Clone, Debug)]
pub struct Place {
    pub network_id: String,
    pub target: String,
    pub kind: PlaceKind,
    pub mapping: IrcCaseMapping,
}

impl Place {
    pub fn same(&self, other: &Place) -> bool {
        self.network_id == other.network_id
            && self.kind == other.kind
            && self.mapping.equals(&self.target, &other.target)
    }
}

/// Whether `rules` hold `wanted`, a permission that is about no place.
pub fn holds(rules: &[Rule], wanted: &Rule) -> bool {
    rules.iter().any(|rule| rule == wanted || *rule == Rule::Everything)
}

/// Whether `rules`, with networks as ids, allow `access` at `place`. `here` is the
/// conversation of the command being answered, if one is.
pub fn allows(rules: &[Rule], access: Access, place: &Place, here: Option<&Place>) -> bool {
    rules.iter().any(|rule| match rule {
        Rule::Here(granted) => *granted == access && here.is_some_and(|here| here.same(place)),
        Rule::Everything => true,
        Rule::Menu | Rule::Ask | Rule::Web(_) => false,
        Rule::On { access: granted, network, scope } => {
            *granted == access
                && *network == place.network_id
                && match (scope, place.kind) {
                    (Scope::Named(name), PlaceKind::Channel | PlaceKind::Direct) => {
                        place.mapping.equals(name, &place.target)
                    }
                    (Scope::Channels, PlaceKind::Channel | PlaceKind::Network) => true,
                    (Scope::Directs, PlaceKind::Direct) => true,
                    _ => false,
                }
        }
    })
}

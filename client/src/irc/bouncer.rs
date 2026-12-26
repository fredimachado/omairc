//! `soju.im/bouncer-networks`: the networks one bouncer login offers, read from
//! `BOUNCER NETWORK` lines, and the standard replies that refuse a `BOUNCER` command.
//! Spec: <https://codeberg.org/emersion/soju/src/branch/master/doc/ext/bouncer-networks.md>.
//! Mirrors `tui/internal/irc/bouncer.go`.

use super::message::IrcMessage;
use super::parser::unescape_tag_value;
use super::wiretext::wire_text;

/// The batch type of a full network listing. It takes no parameters.
pub const BOUNCER_NETWORKS_TYPE: &str = "soju.im/bouncer-networks";

/// Networks kept for one login. A server that names more is not believed, so the table
/// cannot grow without bound.
pub const MAX_BOUNCER_NETWORKS: usize = 256;

/// Where the bouncer's own connection to a network stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BouncerNetworkState {
    /// Not sent, or a word this client does not know.
    #[default]
    Unknown,
    Connected,
    Connecting,
    Disconnected,
}

/// One upstream network of the login. An attribute the server did not send, or sent with no
/// value, is empty or `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BouncerNetwork {
    /// The server's id for the network. It never changes for the network's lifetime.
    pub net_id: String,
    pub name: String,
    pub host: String,
    pub port: Option<u16>,
    pub tls: Option<bool>,
    pub nickname: String,
    pub username: String,
    pub realname: String,
    /// Whether the server says a `pass` is set. The value itself is dropped on arrival, so
    /// nothing that reads this table can show it.
    pub has_password: bool,
    pub state: BouncerNetworkState,
    /// Why the network is down. Text from the server, not checked for secrets.
    pub error: String,
}

impl BouncerNetwork {
    /// Sets one attribute. An empty value clears it, and an unknown name is ignored.
    fn set(&mut self, name: &[u8], value: String) {
        match name {
            b"name" => self.name = value,
            b"host" => self.host = value,
            b"port" => self.port = value.parse().ok().filter(|port| *port != 0),
            b"tls" => {
                self.tls = match value.as_str() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                }
            }
            b"nickname" => self.nickname = value,
            b"username" => self.username = value,
            b"realname" => self.realname = value,
            b"pass" => self.has_password = !value.is_empty(),
            b"state" => {
                self.state = match value.as_str() {
                    "connected" => BouncerNetworkState::Connected,
                    "connecting" => BouncerNetworkState::Connecting,
                    "disconnected" => BouncerNetworkState::Disconnected,
                    _ => BouncerNetworkState::Unknown,
                }
            }
            b"error" => self.error = value,
            _ => {}
        }
    }
}

/// The networks of one login, in the order the server first named them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BouncerNetworks {
    networks: Vec<BouncerNetwork>,
}

impl BouncerNetworks {
    pub fn networks(&self) -> &[BouncerNetwork] {
        &self.networks
    }

    pub fn find(&self, net_id: &str) -> Option<&BouncerNetwork> {
        self.networks
            .iter()
            .find(|network| network.net_id == net_id)
    }

    /// Applies `BOUNCER NETWORK <netid> <attributes>`, which changes only the attributes it
    /// names, or `BOUNCER NETWORK <netid> *`, which removes the network. Any other line is
    /// ignored.
    pub fn apply(&mut self, message: &IrcMessage) {
        if message.command != "BOUNCER"
            || !message.text_param(0).eq_ignore_ascii_case("NETWORK")
            || message.params.len() < 3
        {
            return;
        }
        let net_id = message.text_param(1);
        if net_id.is_empty() || net_id == "*" {
            return;
        }
        let attributes = &message.params[2];
        if attributes == b"*" {
            self.networks.retain(|network| network.net_id != net_id);
            return;
        }

        let index = match self
            .networks
            .iter()
            .position(|network| network.net_id == net_id)
        {
            Some(index) => index,
            None if self.networks.len() < MAX_BOUNCER_NETWORKS => {
                self.networks.push(BouncerNetwork {
                    net_id,
                    ..BouncerNetwork::default()
                });
                self.networks.len() - 1
            }
            None => return,
        };
        for attribute in attributes.split(|&byte| byte == b';') {
            let equals = attribute.iter().position(|&byte| byte == b'=');
            let (name, value) = match equals {
                Some(equals) => (&attribute[..equals], attribute_text(&attribute[equals + 1..])),
                None => (attribute, String::new()),
            };
            self.networks[index].set(name, value);
        }
    }
}

/// An attribute value as display text. The encoding can carry a line break, which no
/// attribute has a use for, so control characters are dropped.
fn attribute_text(raw: &[u8]) -> String {
    wire_text(&unescape_tag_value(raw))
        .chars()
        .filter(|mark| !mark.is_control())
        .collect()
}

/// A refused `BOUNCER` command: `FAIL BOUNCER <code> <subcommand> [context...] <description>`.
/// A field the server left out is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BouncerFailure {
    /// The code as sent, for example `INVALID_NETID`. The spec's list is still open.
    pub code: String,
    /// The refused subcommand, upper-case.
    pub subcommand: String,
    /// The network the command named. Empty for `ADDNETWORK`, which sends `*`.
    pub net_id: String,
    pub attribute: String,
    /// Text from the server, not checked for secrets.
    pub description: String,
}

impl BouncerFailure {
    /// Reads a `FAIL BOUNCER` line. `None` for any other line.
    /// soju leaves out fields the spec asks for: the netid of `UNKNOWN_ATTRIBUTE`, and the
    /// subcommand of an `INVALID_NETID` that refuses a `BIND`. The code says what the last
    /// context field is, so those lines are read too.
    pub fn parse(message: &IrcMessage) -> Option<Self> {
        if message.command != "FAIL"
            || message.params.len() < 3
            || !message.text_param(0).eq_ignore_ascii_case("BOUNCER")
        {
            return None;
        }
        let last = message.params.len() - 1;
        let mut failure = Self {
            code: message.text_param(1).to_ascii_uppercase(),
            description: message.text_param(last),
            ..Self::default()
        };
        let mut context: Vec<String> = (2..last).map(|index| message.text_param(index)).collect();

        match failure.code.as_str() {
            "INVALID_NETID" => failure.net_id = context.pop().unwrap_or_default(),
            "INVALID_ATTRIBUTE" | "READ_ONLY_ATTRIBUTE" | "UNKNOWN_ATTRIBUTE"
            | "NEED_ATTRIBUTE" => {
                failure.attribute = context.pop().unwrap_or_default();
                if context.len() > 1 {
                    failure.net_id = context.pop().unwrap_or_default();
                }
            }
            _ => {}
        }
        if failure.net_id == "*" {
            failure.net_id.clear();
        }
        failure.subcommand = context
            .first()
            .map(|subcommand| subcommand.to_ascii_uppercase())
            .unwrap_or_default();
        Some(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::irc::parser::parse;

    fn message(line: &str) -> IrcMessage {
        parse(line.as_bytes()).expect("a valid line")
    }

    fn table(lines: &[&str]) -> BouncerNetworks {
        let mut networks = BouncerNetworks::default();
        for line in lines {
            networks.apply(&message(line));
        }
        networks
    }

    #[test]
    fn a_network_line_fills_every_attribute() {
        let networks = table(&[
            "BOUNCER NETWORK 42 name=My\\sAwesome\\sNetwork;host=irc.example;port=6697;tls=1;\
             nickname=fred;username=f;realname=Fred\\sM;pass=hunter2;state=disconnected;\
             error=no\\sroute\\:\\sretrying;vendor.example/new=1",
        ]);
        assert_eq!(
            networks.networks(),
            [BouncerNetwork {
                net_id: "42".into(),
                name: "My Awesome Network".into(),
                host: "irc.example".into(),
                port: Some(6697),
                tls: Some(true),
                nickname: "fred".into(),
                username: "f".into(),
                realname: "Fred M".into(),
                has_password: true,
                state: BouncerNetworkState::Disconnected,
                error: "no route; retrying".into(),
            }]
        );
        assert!(!format!("{networks:?}").contains("hunter2"));
    }

    #[test]
    fn a_partial_update_keeps_the_other_attributes_and_an_empty_value_clears() {
        let networks = table(&[
            "BOUNCER NETWORK 42 name=Libera;state=disconnected;error=timeout;pass=x;realname=Fred",
            "bouncer network 42 state=connected;error=;pass;realname",
        ]);
        let network = networks.find("42").expect("the network");
        assert_eq!(network.name, "Libera");
        assert_eq!(network.state, BouncerNetworkState::Connected);
        assert_eq!(network.error, "");
        assert_eq!(network.realname, "");
        assert!(!network.has_password);
    }

    #[test]
    fn a_star_removes_only_the_named_network_and_order_is_kept() {
        let networks = table(&[
            "BOUNCER NETWORK 10 name=a",
            "BOUNCER NETWORK 2 name=b",
            "BOUNCER NETWORK 7 name=c",
            "BOUNCER NETWORK 2 *",
            "BOUNCER NETWORK 99 *",
        ]);
        let ids: Vec<&str> = networks
            .networks()
            .iter()
            .map(|network| network.net_id.as_str())
            .collect();
        assert_eq!(ids, ["10", "7"]);
    }

    #[test]
    fn unusable_values_and_lines_are_ignored() {
        let networks = table(&[
            "BOUNCER NETWORK 1 port=99999;tls=yes;state=sideways;name=a\\r\\nb",
            "BOUNCER NETWORK 2",
            "BOUNCER NETWORK * name=x",
            "BOUNCER ADDNETWORK 3",
            "PRIVMSG NETWORK 4 name=x",
        ]);
        assert_eq!(
            networks.networks(),
            [BouncerNetwork {
                net_id: "1".into(),
                name: "ab".into(),
                ..BouncerNetwork::default()
            }]
        );
    }

    #[test]
    fn the_table_stops_growing_at_its_limit() {
        let mut networks = BouncerNetworks::default();
        for id in 0..MAX_BOUNCER_NETWORKS + 5 {
            networks.apply(&message(&format!("BOUNCER NETWORK {id} name=n")));
        }
        assert_eq!(networks.networks().len(), MAX_BOUNCER_NETWORKS);
        networks.apply(&message("BOUNCER NETWORK 0 name=still-updates"));
        assert_eq!(networks.networks()[0].name, "still-updates");
    }

    #[test]
    fn every_failure_code_is_read() {
        // The line, then the subcommand, netid and attribute it names.
        let cases = [
            ("UNKNOWN_COMMAND FROB :Unknown subcommand", ["FROB", "", ""]),
            ("ACCOUNT_REQUIRED BIND :Authentication required", ["BIND", "", ""]),
            ("REGISTRATION_IS_COMPLETED BIND :Too late", ["BIND", "", ""]),
            ("INVALID_NETID delnetwork 44 :Network not found", ["DELNETWORK", "44", ""]),
            ("INVALID_ATTRIBUTE ADDNETWORK * port :Bad", ["ADDNETWORK", "", "port"]),
            ("READ_ONLY_ATTRIBUTE CHANGENETWORK 44 state :Read-only", ["CHANGENETWORK", "44", "state"]),
            ("UNKNOWN_ATTRIBUTE CHANGENETWORK 44 foo :Unknown", ["CHANGENETWORK", "44", "foo"]),
            ("NEED_ATTRIBUTE ADDNETWORK host :Missing", ["ADDNETWORK", "", "host"]),
            // As soju sends them, short of a field.
            ("INVALID_NETID 44 :Unknown network ID", ["", "44", ""]),
            ("UNKNOWN_ATTRIBUTE CHANGENETWORK foo :Unknown attribute", ["CHANGENETWORK", "", "foo"]),
            ("UNKNOWN_ERROR ADDNETWORK :Failed to create network", ["ADDNETWORK", "", ""]),
        ];
        for (line, [subcommand, net_id, attribute]) in cases {
            let failure = BouncerFailure::parse(&message(&format!("FAIL BOUNCER {line}")))
                .unwrap_or_else(|| panic!("{line} is a failure"));
            assert_eq!(failure.code, line.split(' ').next().unwrap(), "{line}");
            assert_eq!(failure.subcommand, subcommand, "{line}");
            assert_eq!(failure.net_id, net_id, "{line}");
            assert_eq!(failure.attribute, attribute, "{line}");
            assert_eq!(failure.description, line.split_once(" :").unwrap().1, "{line}");
        }
    }

    #[test]
    fn another_commands_failure_is_not_a_bouncer_failure() {
        for line in [
            "FAIL CHATHISTORY INVALID_TARGET LATEST #a :No",
            "FAIL BOUNCER INVALID_NETID",
            "NOTE BOUNCER INVALID_NETID BIND 4 :No",
        ] {
            assert_eq!(BouncerFailure::parse(&message(line)), None, "{line}");
        }
    }
}

//! The networks behind a bouncer login: a connection and a sidebar section each. Every case
//! drives a saved profile over loopbacks, with lines in the order soju sends them.
//! Paired with `tui/internal/connection/bouncernetworks_test.go`.

use crate::controller::controller::Controller;
use crate::controller::persistence::SecretEdits;
use crate::irc::command::{parse, ComposerSurface};
use crate::model::status::{connection_line, network_mark_online};
use crate::session::events::SessionState;
use crate::storage::profilestore::Profile;
use crate::storage::settings::Status;
use crate::util::testdir::TempDir;

use super::persistence::{disk, launch, libera, save, Loopbacks};

pub(super) const SOJU: &str = "network-1";
pub(super) const LIBERA: &str = "network-1.42";
const OFTC: &str = "network-1.43";

pub(super) const BOTH: [&str; 2] = [
    "42 name=Libera;host=irc.libera.chat;state=connected",
    "43 name=OFTC;state=connected",
];

pub(super) fn soju() -> Profile {
    Profile {
        name: "Soju".to_owned(),
        host: "soju.example".to_owned(),
        nick: "fred".to_owned(),
        account: "fred".to_owned(),
        icon_color: Some(3),
        ..Profile::new(SOJU)
    }
}

pub(super) struct Bouncer {
    pub(super) controller: Controller,
    wires: Loopbacks,
    pub(super) dir: TempDir,
}

impl Bouncer {
    /// A saved bouncer profile whose control connection is up and listed `networks`.
    pub(super) fn listed(networks: &[&str]) -> Self {
        let dir = TempDir::new("bouncer-networks");
        let wires = Loopbacks::default();
        let mut controller = launch(&disk(&dir), Box::new(wires.clone()));
        let edits = SecretEdits {
            password: Some("hunter2".to_owned().into()),
            nickserv: None,
        };
        controller.save_profile(soju(), edits);
        assert!(controller.start(SOJU));
        let mut bouncer = Self { controller, wires, dir };
        bouncer.register(SOJU, "");
        bouncer.list(networks);
        bouncer
    }

    pub(super) fn inject(&mut self, network_id: &str, lines: &str) {
        self.wires.get(network_id).inject_bytes(lines.as_bytes());
        self.controller.pump();
    }

    /// Completes the login of one connection, bound to `net_id` unless that is empty.
    pub(super) fn register(&mut self, network_id: &str, net_id: &str) {
        self.wires.get(network_id).complete_connect();
        self.inject(
            network_id,
            &format!(
                ":soju CAP * LS :sasl=PLAIN batch soju.im/bouncer-networks soju.im/bouncer-networks-notify\r\n\
                 :soju CAP * ACK :soju.im/bouncer-networks\r\n\
                 :soju CAP * ACK :soju.im/bouncer-networks-notify\r\n\
                 :soju CAP * ACK :batch\r\n\
                 :soju CAP * ACK :sasl\r\n\
                 :soju AUTHENTICATE +\r\n\
                 :soju 903 * :ok\r\n\
                 :soju 001 fred :Welcome\r\n\
                 :soju 005 fred BOUNCER_NETID={net_id} CHANTYPES=# :are supported\r\n\
                 :soju 422 fred :No MOTD\r\n"
            ),
        );
    }

    /// The control connection's full listing.
    pub(super) fn list(&mut self, networks: &[&str]) {
        let mut lines = ":soju BATCH +1 soju.im/bouncer-networks\r\n".to_owned();
        for network in networks {
            lines += &format!("@batch=1 :soju BOUNCER NETWORK {network}\r\n");
        }
        lines += ":soju BATCH -1\r\n";
        self.inject(SOJU, &lines);
    }

    pub(super) fn written(&self, network_id: &str) -> Vec<String> {
        self.wires
            .get(network_id)
            .written_frames()
            .iter()
            .map(|frame| String::from_utf8_lossy(frame).trim_end().to_owned())
            .collect()
    }

    fn state(&self, network_id: &str) -> SessionState {
        self.controller.session(network_id).expect("a session").state()
    }

    fn line(&self, network_id: &str) -> String {
        connection_line(&self.controller, network_id)
    }
}

#[test]
fn each_listed_network_gets_its_own_bound_connection() {
    let mut bouncer = Bouncer::listed(&BOTH);
    assert_eq!(bouncer.controller.network_order(), [SOJU, LIBERA, OFTC]);
    assert_eq!(bouncer.controller.network_name(LIBERA), "Libera");
    assert!(!bouncer.written(SOJU).iter().any(|line| line.contains("BIND")));

    bouncer.register(LIBERA, "42");
    bouncer.register(OFTC, "43");
    for (network_id, bind) in [(LIBERA, "BOUNCER BIND 42"), (OFTC, "BOUNCER BIND 43")] {
        let written = bouncer.written(network_id);
        let at = written.iter().position(|line| line == bind).expect(bind);
        assert_eq!(written[at + 1], "CAP END");
        // The bouncer's login, with no network named in it: base64 of fred NUL fred NUL hunter2.
        assert!(written.contains(&"AUTHENTICATE ZnJlZABmcmVkAGh1bnRlcjI=".to_owned()));
        assert_eq!(bouncer.state(network_id), SessionState::Registered);
    }
    assert_eq!(bouncer.controller.network_order(), [SOJU, LIBERA, OFTC], "a child lists nothing");
}

#[test]
fn a_child_shows_its_own_channels_and_leaves_the_profile_alone() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.register(LIBERA, "42");
    bouncer.inject(LIBERA, ":fred!f@h JOIN #omarchy\r\n");
    bouncer.inject(SOJU, ":BouncerServ!b@h PRIVMSG fred :hello\r\n");
    let rows = bouncer.controller.conversations();
    let row = rows.iter().find(|row| row.target == "#omarchy").expect("the channel");
    assert_eq!(row.key.network_id, LIBERA);

    let profiles = bouncer.controller.stored_profiles();
    assert_eq!(profiles.len(), 1, "a child is no saved network");
    assert!(profiles[0].autojoin_channels.is_empty());

    // The bouncer keeps the channels, so a reconnect asks for none.
    bouncer.wires.get(LIBERA).remote_close();
    bouncer.controller.pump();
    let session = bouncer.controller.session(LIBERA).expect("a session");
    assert!(session.autojoin_channels().is_empty());
}

#[test]
fn a_profile_that_names_its_network_stays_one_network() {
    let dir = TempDir::new("bouncer-named");
    let wires = Loopbacks::default();
    let mut controller = launch(&disk(&dir), Box::new(wires.clone()));
    let edits = SecretEdits {
        password: Some("hunter2".to_owned().into()),
        nickserv: None,
    };
    let named = Profile {
        bouncer_network: "libera".to_owned(),
        ..soju()
    };
    controller.save_profile(named, edits);
    assert!(controller.start(SOJU));
    let mut bouncer = Bouncer { controller, wires, dir };
    bouncer.register(SOJU, "42");
    bouncer.list(&BOTH);
    assert_eq!(bouncer.controller.network_order(), [SOJU]);
}

#[test]
fn added_removed_and_renamed_networks_follow_the_bouncer() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.register(LIBERA, "42");
    bouncer.inject(LIBERA, ":fred!f@h JOIN #omarchy\r\n");
    bouncer.controller.select_conversation(LIBERA, "#omarchy");

    bouncer.inject(
        SOJU,
        ":soju BOUNCER NETWORK 44 name=Ergo;state=connecting\r\n\
         :soju BOUNCER NETWORK 43 name=Tilde\r\n\
         :soju BOUNCER NETWORK 42 *\r\n",
    );
    assert_eq!(bouncer.controller.network_order(), [SOJU, OFTC, "network-1.44"]);
    assert_eq!(bouncer.controller.network_name(OFTC), "Tilde");
    assert_eq!(bouncer.state("network-1.44"), SessionState::Connecting);
    assert!(bouncer.controller.session(LIBERA).is_none());
    assert!(bouncer.controller.conversations().is_empty());
    assert!(bouncer.controller.shows_status());
    assert_eq!(bouncer.controller.focused_network_id(), SOJU, "its bouncer takes the screen");
}

#[test]
fn losing_the_control_connection_keeps_the_networks() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.register(LIBERA, "42");
    bouncer.wires.get(SOJU).remote_close();
    bouncer.controller.pump();
    assert_eq!(bouncer.controller.network_order(), [SOJU, LIBERA, OFTC]);
    assert_eq!(bouncer.state(LIBERA), SessionState::Registered);
}

#[test]
fn a_relisting_reconnects_nothing_the_user_disconnected() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.register(LIBERA, "42");
    bouncer.register(OFTC, "43");
    assert!(bouncer.controller.disconnect(OFTC));
    bouncer.list(&BOTH);
    assert_eq!(bouncer.state(OFTC), SessionState::Idle);
    assert_eq!(bouncer.state(LIBERA), SessionState::Registered);

    // Apply on the bouncer connects what is off, as it does for any network.
    assert!(bouncer.controller.start(SOJU));
    assert_eq!(bouncer.state(OFTC), SessionState::Connecting);
    assert_eq!(bouncer.state(LIBERA), SessionState::Registered);
}

#[test]
fn disconnecting_the_bouncer_takes_its_networks_down_until_it_is_started() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.register(LIBERA, "42");
    assert!(bouncer.controller.disconnect(SOJU));
    for network_id in [SOJU, LIBERA, OFTC] {
        assert_eq!(bouncer.state(network_id), SessionState::Idle, "{network_id}");
    }
    assert!(!bouncer.controller.can_disconnect(SOJU));

    assert!(bouncer.controller.start(SOJU));
    assert_eq!(bouncer.state(LIBERA), SessionState::Idle, "it waits for the list");
    bouncer.register(SOJU, "");
    bouncer.list(&BOTH);
    assert_eq!(bouncer.state(LIBERA), SessionState::Connecting);

    // The networks are still up when only the control connection is not.
    bouncer.inject(SOJU, "ERROR :bye\r\n");
    assert!(bouncer.controller.can_disconnect(SOJU));
}

#[test]
fn a_new_password_rebuilds_the_networks_and_a_new_login_drops_them() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.register(LIBERA, "42");
    let first = bouncer.wires.get(LIBERA);
    let edits = SecretEdits {
        password: Some("changed".to_owned().into()),
        nickserv: None,
    };
    bouncer.controller.save_profile(soju(), edits);
    assert!(bouncer.controller.start(SOJU));
    bouncer.register(SOJU, "");
    bouncer.list(&BOTH);
    assert!(!std::rc::Rc::ptr_eq(&first, &bouncer.wires.get(LIBERA)));
    assert_eq!(bouncer.state(LIBERA), SessionState::Connecting);

    let moved = Profile {
        account: "ana".to_owned(),
        ..soju()
    };
    save(&mut bouncer.controller, moved);
    assert!(bouncer.controller.start(SOJU));
    assert_eq!(bouncer.controller.network_order(), [SOJU]);
}

#[test]
fn removing_the_bouncer_removes_its_networks() {
    let mut bouncer = Bouncer::listed(&BOTH);
    save(&mut bouncer.controller, libera("network-2"));
    bouncer.register(LIBERA, "42");
    bouncer.inject(LIBERA, ":ana!a@h PRIVMSG fred :hi\r\n");
    bouncer.controller.select_conversation(LIBERA, "ana");
    bouncer.controller.set_network_collapsed(OFTC, true);
    assert_eq!(bouncer.controller.forget_network(SOJU), Status::Written);
    assert_eq!(bouncer.controller.known_network_ids(), ["network-2"]);
    assert_eq!(bouncer.controller.network_order(), ["network-2"]);
    assert!(bouncer.controller.selected().is_none());
    assert!(bouncer.controller.conversations().is_empty());
    let text = std::fs::read_to_string(bouncer.dir.path().join("omairc.conf")).expect("conf");
    assert!(!text.contains(SOJU), "{text}");
}

#[test]
fn networks_stay_under_their_bouncer_and_only_the_bouncer_moves() {
    let mut bouncer = Bouncer::listed(&BOTH);
    save(&mut bouncer.controller, libera("network-2"));
    assert_eq!(bouncer.controller.network_order(), [SOJU, LIBERA, OFTC, "network-2"]);
    assert!(!bouncer.controller.move_network(OFTC, -1));
    assert!(bouncer.controller.move_network(SOJU, 1));
    assert_eq!(bouncer.controller.network_order(), ["network-2", SOJU, LIBERA, OFTC]);

    let text = std::fs::read_to_string(bouncer.dir.path().join("omairc.conf")).expect("conf");
    assert!(text.contains("networkOrder=network-2, network-1\n"), "{text}");
}

#[test]
fn a_folded_network_stays_folded_before_the_bouncer_lists_it_again() {
    let mut bouncer = Bouncer::listed(&BOTH);
    save(&mut bouncer.controller, libera("network-2"));
    bouncer.controller.set_network_collapsed(OFTC, true);

    let mut again = launch(&disk(&bouncer.dir), Box::new(Loopbacks::default()));
    again.set_network_collapsed("network-2", true);
    let again = launch(&disk(&bouncer.dir), Box::new(Loopbacks::default()));
    assert!(again.is_network_collapsed(OFTC));
    assert!(again.is_network_collapsed("network-2"));
}

#[test]
fn a_network_the_bouncer_cannot_reach_says_why() {
    let mut bouncer = Bouncer::listed(&["42 name=Libera;state=disconnected;error=no\\sroute"]);
    assert_eq!(bouncer.line(LIBERA), "Connecting", "our own connection comes first");
    bouncer.register(LIBERA, "42");
    assert_eq!(bouncer.line(LIBERA), "no route");
    assert!(!network_mark_online(&bouncer.line(LIBERA)));

    for (attributes, want) in [
        ("error=", "Offline"),
        ("state=connecting", "Connecting"),
        ("error=pass\\shunter2", "Connecting"),
        ("state=connected;error=", "Connected"),
    ] {
        bouncer.inject(SOJU, &format!(":soju BOUNCER NETWORK 42 {attributes}\r\n"));
        assert_eq!(bouncer.line(LIBERA), want, "{attributes}");
    }
}

#[test]
fn a_refused_bind_shows_on_the_network_and_is_not_retried() {
    let mut bouncer = Bouncer::listed(&BOTH);
    bouncer.wires.get(LIBERA).complete_connect();
    bouncer.inject(
        LIBERA,
        ":soju CAP * LS :sasl=PLAIN soju.im/bouncer-networks\r\n\
         :soju CAP * ACK :soju.im/bouncer-networks\r\n\
         :soju CAP * ACK :sasl\r\n:soju AUTHENTICATE +\r\n:soju 903 * :ok\r\n\
         :soju FAIL BOUNCER INVALID_NETID 42 :Unknown network ID\r\n",
    );
    assert_eq!(bouncer.line(LIBERA), "Unknown network ID");
    assert_eq!(bouncer.state(LIBERA), SessionState::Failed);
}

#[test]
fn a_child_uses_the_bouncers_settings() {
    let mut bouncer = Bouncer::listed(&["a/b name=Odd", "42 state=connected"]);
    let odd = "network-1.a_2fb";
    assert_eq!(bouncer.controller.network_order(), [SOJU, odd, LIBERA]);
    assert_eq!(bouncer.controller.network_name(LIBERA), "42", "a nameless network shows its id");
    assert_eq!(bouncer.controller.profile_network(odd), SOJU);
    assert_eq!(bouncer.controller.profile_network("network-9"), "network-9");

    bouncer.controller.open_status(odd);
    bouncer.controller.dispatch(ComposerSurface::Status, &parse("/disconnect"));
    assert_eq!(bouncer.state(odd), SessionState::Idle);
    assert_eq!(bouncer.state(SOJU), SessionState::Registered);
}

//! `soju.im/bouncer-networks` over the wire: the listing batch, pushed changes, the Status
//! lines, and what never reaches Status.

use super::batch::history_config;
use super::fixture::Fixture;
use crate::irc::bouncer::{BouncerAttributes, BouncerEdit, BouncerNetwork, BouncerNetworkState};
use crate::irc::statusentry;
use crate::session::bouncer::{
    BIND_UNAVAILABLE_MESSAGE, EDIT_BUSY_MESSAGE, EDIT_CUT_OFF_MESSAGE, EDIT_REFUSED_MESSAGE,
    EDIT_TOO_LONG_MESSAGE, EDIT_UNANSWERED_MESSAGE, EDIT_UNAVAILABLE_MESSAGE,
};
use crate::session::config::SessionConfig;
use crate::session::events::{ErrorKind, SessionEvent, SessionState};

const CAPS: &str = "batch soju.im/bouncer-networks soju.im/bouncer-networks-notify";

/// Registers on a bouncer, bound to network 42, with two networks in the first listing.
fn bound_fixture() -> Fixture {
    let fx = Fixture::new(history_config());
    fx.connect_tls();
    fx.inject(&format!(
        ":soju CAP omairc LS :{CAPS}\r\n\
         :soju CAP omairc ACK :soju.im/bouncer-networks\r\n\
         :soju CAP omairc ACK :soju.im/bouncer-networks-notify\r\n\
         :soju CAP omairc ACK :batch\r\n\
         :soju 001 omairc :Welcome\r\n\
         :soju 005 omairc BOUNCER_NETID=42 :are supported\r\n\
         :soju BATCH +1 soju.im/bouncer-networks\r\n\
         @batch=1 :soju BOUNCER NETWORK 42 name=Libera;state=connected;pass=hunter2\r\n\
         @batch=1 :soju BOUNCER NETWORK 43 name=OFTC;state=disconnected\r\n\
         :soju BATCH -1\r\n"
    ));
    fx
}

/// A login that can bind: an account secret, and network 42 when `net_id` names it.
fn login_config(net_id: &str) -> SessionConfig {
    SessionConfig {
        password: "secret".to_owned().into(),
        bouncer_net_id: net_id.to_owned(),
        ..history_config()
    }
}

/// Logs in with SASL and stops just before the server's welcome.
fn negotiated(config: SessionConfig, caps: &[&str]) -> Fixture {
    let fx = Fixture::new(config);
    fx.connect_tls();
    fx.inject(&format!(":soju CAP omairc LS :sasl=PLAIN {}\r\n", caps.join(" ")));
    for cap in caps {
        fx.inject(&format!(":soju CAP omairc ACK :{cap}\r\n"));
    }
    fx.inject(":soju CAP omairc ACK :sasl\r\n:soju AUTHENTICATE +\r\n:soju 903 omairc :ok\r\n");
    fx
}

const BOTH_CAPS: [&str; 3] = [
    "batch",
    "soju.im/bouncer-networks",
    "soju.im/bouncer-networks-notify",
];

/// The names in every `BouncerNetworksChanged` so far.
fn published(fx: &Fixture) -> Vec<Vec<String>> {
    fx.events()
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::BouncerNetworksChanged { networks, .. } => {
                Some(networks.into_iter().map(|network| network.name).collect())
            }
            _ => None,
        })
        .collect()
}

const LISTING: &str = ":soju BATCH +1 soju.im/bouncer-networks\r\n\
     @batch=1 :soju BOUNCER NETWORK 42 name=Libera\r\n\
     @batch=1 :soju BOUNCER NETWORK 43 name=OFTC\r\n\
     :soju BATCH -1\r\n";

fn names(fx: &Fixture) -> Vec<String> {
    fx.session
        .bouncer_networks()
        .networks()
        .iter()
        .map(|network| network.name.clone())
        .collect()
}

/// Every line Status would show, as the controller builds it.
fn status_texts(fx: &Fixture) -> Vec<String> {
    fx.events()
        .into_iter()
        .flat_map(|event| match event {
            SessionEvent::Lifecycle { text, .. } => vec![text],
            SessionEvent::ErrorOccurred { message, .. } => vec![message],
            SessionEvent::Inbound {
                network_id,
                message,
                nick,
                channel_types,
                at,
                ..
            } if statusentry::keeps_incoming(&message, &nick, &channel_types) => {
                statusentry::incoming_all(&network_id, &message, &channel_types, at)
                    .iter()
                    .map(|entry| entry.text.clone())
                    .collect()
            }
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn both_bouncer_caps_are_requested_on_their_own_lines() {
    let fx = bound_fixture();
    assert!(fx.wrote("CAP REQ :soju.im/bouncer-networks\r\n"));
    assert!(fx.wrote("CAP REQ :soju.im/bouncer-networks-notify\r\n"));
}

#[test]
fn a_listing_fills_the_table_and_the_next_one_replaces_it() {
    let fx = bound_fixture();
    assert_eq!(names(&fx), ["Libera", "OFTC"]);

    fx.inject(
        ":soju BATCH +2 soju.im/bouncer-networks\r\n\
         @batch=2 :soju BOUNCER NETWORK 44 name=Ergo\r\n",
    );
    assert_eq!(names(&fx), ["Libera", "OFTC"], "an open listing changes nothing yet");
    fx.inject(":soju BATCH -2\r\n");
    assert_eq!(names(&fx), ["Ergo"]);
}

#[test]
fn pushed_changes_update_and_remove_networks() {
    let fx = bound_fixture();
    fx.inject(
        ":soju BOUNCER NETWORK 43 state=connecting\r\n\
         :soju BOUNCER NETWORK 42 *\r\n",
    );
    let networks = fx.session.bouncer_networks();
    assert_eq!(networks.networks().len(), 1);
    let oftc = networks.find("43").expect("network 43");
    assert_eq!(oftc.name, "OFTC");
    assert_eq!(oftc.state, BouncerNetworkState::Connecting);
}

#[test]
fn status_reports_only_the_bound_network_coming_and_going() {
    let fx = bound_fixture();
    fx.inject(
        ":soju BOUNCER NETWORK 42 state=disconnected\r\n\
         :soju BOUNCER NETWORK 42 error=timeout\r\n\
         :soju BOUNCER NETWORK 43 state=connected\r\n\
         :soju BOUNCER NETWORK 42 state=connected;error=\r\n\
         :soju BOUNCER NETWORK 42 state=connected\r\n\
         :soju BOUNCER NETWORK 42 error=reset\r\n\
         :soju BOUNCER NETWORK 42 state=disconnected\r\n",
    );
    // soju explains the last one itself, in a notice.
    let lines: Vec<String> = status_texts(&fx)
        .into_iter()
        .filter(|text| text.starts_with("Bouncer "))
        .collect();
    assert_eq!(
        lines,
        ["Bouncer disconnected from Libera", "Bouncer connected to Libera"]
    );
}

#[test]
fn a_bouncer_password_never_reaches_status_or_the_translator() {
    let fx = bound_fixture();
    fx.inject(
        ":soju BOUNCER NETWORK 42 pass=hunter2\r\n\
         :soju FAIL BOUNCER INVALID_ATTRIBUTE ADDNETWORK * pass :hunter2 is too short\r\n\
         :soju FAIL BOUNCER UNKNOWN_ERROR ADDNETWORK :Could not use pass=hunter2\r\n\
         :soju BOUNCER NETWORK 42 pass=hunter2\x00\r\n\
         :soju FAIL BOUNCER INVALID_NETID DELNETWORK 9 :Network not found\r\n",
    );
    let status = status_texts(&fx);
    assert!(!status.iter().any(|text| text.contains("hunter2")), "{status:?}");
    assert!(status.iter().any(|text| text == "Network not found"), "{status:?}");
    assert!(status.iter().any(|text| text.contains("Malformed IRC")), "{status:?}");
    assert!(!fx.messages().iter().any(|message| message.command == "BOUNCER"));
    assert!(fx.session.bouncer_networks().find("42").unwrap().has_password);
}

#[test]
fn the_table_is_dropped_with_the_cap_and_with_the_connection() {
    let fx = bound_fixture();
    fx.inject(":soju CAP omairc DEL :soju.im/bouncer-networks\r\n");
    assert!(names(&fx).is_empty());
    fx.inject(":soju BOUNCER NETWORK 42 name=Libera\r\n");
    assert!(names(&fx).is_empty(), "a line without the cap is ignored");

    let fx = bound_fixture();
    fx.reconnect_registered();
    assert!(names(&fx).is_empty());
}

#[test]
fn a_bound_session_binds_after_sasl_and_before_cap_end() {
    let fx = negotiated(login_config("42"), &BOTH_CAPS);
    let frames = fx.frames();
    let at = |want: &str| {
        frames
            .iter()
            .position(|frame| frame == want)
            .unwrap_or_else(|| panic!("{want:?} in {frames:?}"))
    };
    let login = frames
        .iter()
        .rposition(|frame| frame.starts_with("AUTHENTICATE "))
        .expect("a login");
    assert!(login < at("BOUNCER BIND 42\r\n"));
    assert_eq!(at("BOUNCER BIND 42\r\n") + 1, at("CAP END\r\n"));

    fx.inject(":soju 001 omairc :Welcome\r\n:soju 005 omairc BOUNCER_NETID=42 :are supported\r\n");
    assert_eq!(fx.session.state(), SessionState::Registered);
    fx.inject(":soju CAP omairc NEW :setname\r\n:soju CAP omairc ACK :setname\r\n");
    let binds = fx.frames().iter().filter(|frame| frame.contains("BIND")).count();
    assert_eq!(binds, 1, "a registered connection cannot bind again");
}

#[test]
fn an_unbound_session_never_binds() {
    let fx = negotiated(login_config(""), &BOTH_CAPS);
    assert!(fx.wrote("CAP END\r\n"));
    assert!(!fx.frames().iter().any(|frame| frame.starts_with("BOUNCER ")));
}

#[test]
fn a_bound_session_does_not_register_without_the_cap_or_the_login() {
    // The server has no bouncer cap.
    let fx = negotiated(login_config("42"), &["batch"]);
    assert!(!fx.wrote("CAP END\r\n"));
    assert_eq!(fx.error_messages(), [BIND_UNAVAILABLE_MESSAGE]);

    // No secret, so no SASL login.
    let mut config = login_config("42");
    config.password = Default::default();
    let fx = Fixture::new(config);
    fx.connect_tls();
    fx.inject(
        ":soju CAP omairc LS :soju.im/bouncer-networks\r\n\
         :soju CAP omairc ACK :soju.im/bouncer-networks\r\n",
    );
    assert!(!fx.wrote("CAP END\r\n"));
    assert_eq!(fx.error_messages(), [BIND_UNAVAILABLE_MESSAGE]);

    // No CAP at all, so the server registers it straight away.
    let fx = Fixture::new(login_config("42"));
    fx.connect_tls();
    fx.inject(":irc 421 omairc CAP :Unknown command\r\n:irc 001 omairc :Welcome\r\n");
    assert_eq!(fx.registered_count(), 0);
    assert_eq!(fx.error_messages(), [BIND_UNAVAILABLE_MESSAGE]);
}

#[test]
fn a_refused_bind_fails_the_session_for_good() {
    for (reply, want) in [
        ("INVALID_NETID 42 :Unknown network ID", "Unknown network ID"),
        ("UNKNOWN_ERROR BIND :pass hunter2 is wrong", "The bouncer refused this network"),
    ] {
        let fx = negotiated(login_config("42"), &BOTH_CAPS);
        fx.inject(&format!(
            ":soju FAIL BOUNCER {reply}\r\n:soju 001 omairc :Welcome\r\n"
        ));
        assert_eq!(fx.errors(), [(ErrorKind::Registration, want.to_owned())]);
        assert_eq!(fx.session.state(), SessionState::Failed);
        assert_eq!(fx.registered_count(), 0);
        assert!(fx.reconnects().is_empty());
    }
}

#[test]
fn an_unbound_session_reports_the_listing_and_each_change() {
    let fx = negotiated(login_config(""), &BOTH_CAPS);
    fx.inject(":soju 001 omairc :Welcome\r\n:soju BOUNCER NETWORK 41 name=Early\r\n");
    assert!(published(&fx).is_empty(), "a partial table is not the list");

    fx.inject(LISTING);
    fx.inject(
        ":soju BOUNCER NETWORK 43 name=Ergo\r\n\
         :soju BOUNCER NETWORK 43 name=Ergo\r\n\
         :soju BOUNCER NETWORK 42 *\r\n",
    );
    let lists = [vec!["Libera", "OFTC"], vec!["Libera", "Ergo"], vec!["Ergo"]];
    assert_eq!(published(&fx), lists);

    fx.inject(":soju CAP omairc DEL :soju.im/bouncer-networks\r\n");
    fx.reconnect_registered();
    assert_eq!(published(&fx), lists, "losing the cap or the connection says nothing");
}

#[test]
fn a_bound_session_does_not_report_the_listing() {
    let fx = negotiated(login_config("42"), &BOTH_CAPS);
    fx.inject(":soju 001 omairc :Welcome\r\n");
    fx.inject(LISTING);
    assert!(published(&fx).is_empty());

    // An `account/network` login, which the server bound.
    let fx = negotiated(login_config(""), &BOTH_CAPS);
    fx.inject(":soju 001 omairc :Welcome\r\n:soju 005 omairc BOUNCER_NETID=42 :are supported\r\n");
    fx.inject(LISTING);
    assert!(published(&fx).is_empty());
}

#[test]
fn the_listing_is_requested_only_when_the_server_will_not_send_it() {
    let asks = |fx: &Fixture| {
        let frames = fx.frames();
        frames.iter().filter(|frame| frame.contains("LISTNETWORKS")).count()
    };
    let welcome = ":soju 001 omairc :Welcome\r\n:soju 422 omairc :No MOTD\r\n";

    let fx = negotiated(login_config(""), &BOTH_CAPS);
    fx.inject(welcome);
    assert_eq!(asks(&fx), 0, "notify sends it unasked");

    let fx = negotiated(login_config(""), &BOTH_CAPS[..2]);
    fx.inject(welcome);
    assert_eq!(asks(&fx), 1);
    fx.inject(LISTING);
    assert_eq!(published(&fx), [["Libera", "OFTC"]]);
    fx.inject(":soju 422 omairc :No MOTD\r\n");
    assert_eq!(asks(&fx), 1, "a later /motd does not ask again");

    let fx = negotiated(login_config("42"), &BOTH_CAPS[..2]);
    fx.inject(welcome);
    assert_eq!(asks(&fx), 0, "a bound connection does not manage the login");
}

/// A registered control connection that has the list.
fn control_fixture(caps: &[&str]) -> Fixture {
    let fx = negotiated(login_config(""), caps);
    fx.inject(":soju 001 omairc :Welcome\r\n");
    fx.inject(LISTING);
    fx
}

/// Adds a network called `name`, with the server password `hunter; 2`.
fn add_edit(name: &str) -> BouncerEdit {
    let network = BouncerNetwork {
        name: name.to_owned(),
        host: "irc.ergo.chat".to_owned(),
        ..BouncerNetwork::default()
    };
    let password = Some("hunter; 2".to_owned().into());
    BouncerEdit::Add(BouncerAttributes::between(None, &network, password))
}

/// How every change so far ended.
fn answers(fx: &Fixture) -> Vec<Result<String, String>> {
    fx.events()
        .into_iter()
        .filter_map(|event| match event {
            SessionEvent::BouncerEditFinished { outcome, .. } => Some(outcome),
            _ => None,
        })
        .collect()
}

#[test]
fn an_edit_goes_out_and_ends_with_the_bouncers_answer() {
    let fx = control_fixture(&BOTH_CAPS);
    let rename = BouncerNetwork {
        name: "Libera Chat".to_owned(),
        ..BouncerNetwork::default()
    };
    let attributes = BouncerAttributes::between(Some(&BouncerNetwork::default()), &rename, None);
    let net_id = "42".to_owned();
    for (edit, sent, answer, id) in [
        (
            add_edit("Ergo"),
            "ADDNETWORK host=irc.ergo.chat;port=6697;tls=1;name=Ergo;pass=hunter\\:\\s2",
            "ADDNETWORK 44",
            "44",
        ),
        (
            BouncerEdit::Change { net_id: net_id.clone(), attributes },
            "CHANGENETWORK 42 name=Libera\\sChat",
            "CHANGENETWORK 42",
            "42",
        ),
        (BouncerEdit::Delete { net_id }, "DELNETWORK 42", "DELNETWORK 42", "42"),
    ] {
        let before = answers(&fx).len();
        assert_eq!(fx.session.edit_bouncer(edit), Ok(()));
        assert_eq!(fx.last_frame(), format!("BOUNCER {sent}\r\n"));
        assert_eq!(fx.session.edit_bouncer(add_edit("Other")), Err(EDIT_BUSY_MESSAGE));
        fx.inject(":soju BOUNCER NETWORK 43 state=connected\r\n");
        assert_eq!(answers(&fx).len(), before, "a pushed change is no answer");
        fx.inject(&format!(":soju BOUNCER {answer}\r\n"));
        assert_eq!(answers(&fx)[before..], [Ok(id.to_owned())]);
    }
    assert!(!fx.wrote("BOUNCER LISTNETWORKS\r\n"), "the server pushes its changes");
}

#[test]
fn a_refused_edit_says_why_and_never_shows_the_password() {
    let fx = control_fixture(&BOTH_CAPS);
    for (line, want) in [
        ("UNKNOWN_ERROR ADDNETWORK :Failed to create network: name taken", "Failed to create network: name taken"),
        ("NEED_ATTRIBUTE ADDNETWORK host :Missing host", "Missing host"),
        ("UNKNOWN_ERROR ADDNETWORK :Bad value hunter; 2", EDIT_REFUSED_MESSAGE),
        ("INVALID_ATTRIBUTE ADDNETWORK pass hunter\\:\\s2 :No", EDIT_REFUSED_MESSAGE),
    ] {
        assert_eq!(fx.session.edit_bouncer(add_edit("Ergo")), Ok(()));
        let before = answers(&fx).len();
        fx.inject(":soju FAIL BOUNCER INVALID_NETID DELNETWORK 9 :Not this one\r\n");
        assert_eq!(answers(&fx).len(), before);
        fx.inject(&format!(":soju FAIL BOUNCER {line}\r\n"));
        assert_eq!(answers(&fx)[before..], [Err(want.to_owned())], "{line}");
    }
    let status = status_texts(&fx);
    assert!(!status.iter().any(|text| text.contains("hunter")), "{status:?}");
}

#[test]
fn an_edit_ends_when_the_bouncer_goes_quiet_or_away() {
    let fx = control_fixture(&BOTH_CAPS);
    assert_eq!(fx.session.edit_bouncer(add_edit("Ergo")), Ok(()));
    fx.clock.advance(std::time::Duration::from_millis(45000));
    assert_eq!(answers(&fx), [Err(EDIT_UNANSWERED_MESSAGE.to_owned())]);
    fx.inject(":soju BOUNCER ADDNETWORK 44\r\n");
    assert_eq!(answers(&fx).len(), 1, "a late answer is for nothing");

    assert_eq!(fx.session.edit_bouncer(add_edit("Ergo")), Ok(()));
    fx.transport.remote_close();
    assert_eq!(answers(&fx)[1..], [Err(EDIT_CUT_OFF_MESSAGE.to_owned())]);
}

#[test]
fn only_a_connected_control_connection_takes_an_edit() {
    let bound = negotiated(login_config("42"), &BOTH_CAPS);
    bound.inject(":soju 001 omairc :Welcome\r\n");
    let early = negotiated(login_config(""), &BOTH_CAPS);
    let plain = control_fixture(&["batch"]);
    for fx in [bound, early, plain] {
        assert_eq!(fx.session.edit_bouncer(add_edit("Ergo")), Err(EDIT_UNAVAILABLE_MESSAGE));
        assert!(!fx.frames().iter().any(|frame| frame.contains("ADDNETWORK")));
    }
    let fx = control_fixture(&BOTH_CAPS);
    assert_eq!(
        fx.session.edit_bouncer(add_edit(&"x".repeat(600))),
        Err(EDIT_TOO_LONG_MESSAGE)
    );
    assert!(answers(&fx).is_empty());
}

#[test]
fn a_server_that_pushes_nothing_is_asked_for_the_list_after_an_edit() {
    let fx = control_fixture(&["batch", "soju.im/bouncer-networks"]);
    let asked = || {
        let frames = fx.frames();
        frames.iter().filter(|frame| frame.contains("LISTNETWORKS")).count()
    };
    let before = asked();
    assert_eq!(fx.session.edit_bouncer(add_edit("Ergo")), Ok(()));
    fx.inject(":soju BOUNCER ADDNETWORK 44\r\n");
    assert_eq!(asked(), before + 1);
}

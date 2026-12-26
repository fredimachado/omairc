//! `soju.im/bouncer-networks` over the wire: the listing batch, pushed changes, the Status
//! lines, and what never reaches Status.

use super::batch::history_config;
use super::fixture::Fixture;
use crate::irc::bouncer::BouncerNetworkState;
use crate::irc::statusentry;
use crate::session::events::SessionEvent;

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

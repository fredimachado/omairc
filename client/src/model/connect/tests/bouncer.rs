//! A bouncer's networks on the sheet: the rail, the shorter form, and what Apply and Remove
//! ask the bouncer for. Paired with `tui/internal/connection/bounceredit_test.go`.

use super::*;
use crate::irc::bouncer::{BouncerAttributes, BouncerEdit, BouncerNetwork};

const SOJU: &str = "soju";
const LIBERA: &str = "soju.42";

fn listed(net_id: &str, name: &str) -> BouncerRow {
    BouncerRow {
        network_id: format!("{SOJU}.{net_id}"),
        network: BouncerNetwork {
            net_id: net_id.to_owned(),
            name: name.to_owned(),
            host: format!("irc.{}.example", name.to_lowercase()),
            nickname: "fred".to_owned(),
            ..BouncerNetwork::default()
        },
        state: "Connected".to_owned(),
        password_saved: false,
    }
}

fn lists(rows: Vec<BouncerRow>) -> BTreeMap<String, Vec<BouncerRow>> {
    BTreeMap::from([(SOJU.to_owned(), rows)])
}

/// A bouncer with Libera and OFTC, and a network of its own after it.
fn bouncer_sheet() -> ConnectState {
    let saved = [stored(SOJU, "Soju", "fred"), stored("ergo", "Ergo", "fred")];
    let mut state = ConnectState::from_stored(&saved);
    state.sync_bouncers(lists(vec![listed("42", "Libera"), listed("43", "OFTC")]));
    state
}

fn rail(state: &ConnectState) -> Vec<String> {
    let rows = state.rows();
    let label = |id: &String| rows.iter().find(|row| row.network_id == *id).unwrap().label.clone();
    state
        .rail_stops()
        .iter()
        .map(|stop| match stop {
            Stop::Network(id) => label(id),
            Stop::AddBouncerNetwork(bouncer) => state.add_to_bouncer_label(bouncer),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_bouncers_networks_sit_under_it_with_a_row_that_adds_one() {
    let mut state = bouncer_sheet();
    let all = ["Soju", "Libera", "OFTC", "+ Add to Soju", "Ergo", "AddNetwork"];
    assert_eq!(rail(&state), all);
    let behind: Vec<bool> = state.rows().iter().map(|row| row.behind_bouncer).collect();
    assert_eq!(behind, [false, true, true, false]);

    // A network with neither a name nor a host goes by its id.
    let mut nameless = listed("44", "");
    nameless.network.host.clear();
    state.sync_bouncers(lists(vec![nameless]));
    assert_eq!(rail(&state)[1], "44");

    state.sync_bouncers(lists(Vec::new()));
    assert_eq!(rail(&state), ["Soju", "+ Add to Soju", "Ergo", "AddNetwork"]);
}

#[test]
fn a_bouncers_network_has_the_fields_the_bouncer_keeps() {
    let mut state = bouncer_sheet();
    assert!(state.select(LIBERA));
    assert_eq!(state.behind(), Some(SOJU));
    assert_eq!(state.text(ConnectField::Host), "irc.libera.example");
    assert_eq!(state.text(ConnectField::Port), "6697");
    assert_eq!(state.bouncer_state(), "Soju: Connected");
    assert_eq!(state.initial_focus(), Stop::Field(ConnectField::Name));
    let fields: Vec<ConnectField> = state
        .stops(false)
        .into_iter()
        .filter_map(|stop| match stop {
            Stop::Field(field) => Some(field),
            _ => None,
        })
        .collect();
    assert_eq!(
        fields,
        [
            ConnectField::Name,
            ConnectField::Host,
            ConnectField::Port,
            ConnectField::Nick,
            ConnectField::Username,
            ConnectField::RealName,
            ConnectField::ServerPassword,
        ]
    );
    assert!(!state.stops(false).contains(&Stop::ConnectOnStartup));
    assert!(state.can_remove(), "its bouncer is there to show");
}

#[test]
fn apply_asks_for_what_changed_and_locks_the_form_until_the_answer() {
    let mut state = bouncer_sheet();
    state.select(LIBERA);
    assert_eq!(state.bouncer_change(), None);
    state.set_text(ConnectField::Name, "Libera Chat ");
    let before = listed("42", "Libera").network;
    let after = BouncerNetwork {
        name: "Libera Chat".to_owned(),
        ..before.clone()
    };
    let change = BouncerEdit::Change {
        net_id: "42".to_owned(),
        attributes: BouncerAttributes::between(Some(&before), &after, None),
    };
    assert_eq!(state.bouncer_change(), Some(change));

    state.note_bouncer_edit(false, Ok(()));
    assert_eq!(state.bouncer_notice(), "Waiting for the bouncer");
    state.set_text(ConnectField::Name, "typed too late");
    assert_eq!(state.text(ConnectField::Name), "Libera Chat ");
    assert!(!state.select("ergo") && !state.can_add() && !state.can_remove());

    state.finish_bouncer_edit(SOJU, Err("Name taken".to_owned()));
    assert_eq!(state.bouncer_notice(), "Name taken");
    assert_eq!(state.text(ConnectField::Name), "Libera Chat ", "the draft is kept");
    assert!(!state.take_close_request());

    state.note_bouncer_edit(false, Ok(()));
    state.sync_bouncers(lists(vec![listed("42", "Libera Chat"), listed("43", "OFTC")]));
    state.finish_bouncer_edit(SOJU, Ok(LIBERA.to_owned()));
    assert!(state.take_close_request() && !state.take_close_request());
    assert_eq!((state.selected(), state.phase()), (LIBERA, DraftPhase::Clean));
}

#[test]
fn a_network_is_added_to_the_bouncer_its_row_names() {
    let mut state = bouncer_sheet();
    assert!(!state.add_to_bouncer("ergo"), "not a bouncer");
    assert!(state.add_to_bouncer(SOJU));
    assert_eq!(rail(&state), ["Soju", "Libera", "OFTC", "New network", "Ergo"]);
    assert_eq!(state.problem(), Some(Problem::MissingHost));
    state.set_text(ConnectField::Host, "irc.ergo.example");
    assert_eq!(state.problem(), None, "the nick is the bouncer's to fill in");
    state.set_text(ConnectField::Nick, "two words");
    assert_eq!(state.problem(), Some(Problem::UnsendableIdentity));
    state.set_text(ConnectField::Nick, "");
    assert!(matches!(state.bouncer_change(), Some(BouncerEdit::Add(_))));

    state.note_bouncer_edit(false, Err("Offline".to_owned()));
    assert_eq!(state.bouncer_notice(), "Offline");
    state.note_bouncer_edit(false, Ok(()));
    state.finish_bouncer_edit(SOJU, Ok("soju.44".to_owned()));
    assert_eq!(state.selected(), SOJU, "the list does not have it yet");

    state.add_to_bouncer(SOJU);
    state.discard();
    assert_eq!(state.selected(), SOJU);
}

#[test]
fn remove_takes_two_presses_and_returns_to_the_bouncer() {
    let mut state = bouncer_sheet();
    state.select(LIBERA);
    assert_eq!(state.remove_from_bouncer(), None);
    assert!(state.remove_armed());
    let delete = BouncerEdit::Delete {
        net_id: "42".to_owned(),
    };
    assert_eq!(state.remove_from_bouncer(), Some(delete));
    state.note_bouncer_edit(true, Ok(()));
    state.finish_bouncer_edit(SOJU, Ok(LIBERA.to_owned()));
    assert_eq!(state.selected(), SOJU);
    assert_eq!(state.focus_request, Some(Stop::Network(SOJU.to_owned())));
    assert!(!state.take_close_request(), "the sheet stays open");
}

#[test]
fn a_draft_follows_the_bouncer_until_it_is_edited() {
    let mut state = bouncer_sheet();
    state.select(LIBERA);
    state.sync_bouncers(lists(vec![listed("42", "Renamed")]));
    assert_eq!(state.text(ConnectField::Name), "Renamed");
    state.set_text(ConnectField::Name, "Mine");
    state.sync_bouncers(lists(vec![listed("42", "Again")]));
    assert_eq!(state.text(ConnectField::Name), "Mine");
    state.sync_bouncers(lists(Vec::new()));
    assert_eq!((state.selected(), state.phase()), (SOJU, DraftPhase::Clean));

    state.add_to_bouncer(SOJU);
    state.sync_bouncers(BTreeMap::new());
    assert_eq!((state.selected(), state.behind()), (SOJU, None));
}

#[test]
fn a_saved_password_is_forgotten_with_apply() {
    let saved = BouncerRow {
        password_saved: true,
        ..listed("42", "Libera")
    };
    let mut state = bouncer_sheet();
    state.sync_bouncers(lists(vec![saved, listed("43", "OFTC")]));
    state.select("soju.43");
    assert!(!state.can_forget(Secret::Password));
    state.select(LIBERA);
    assert_eq!(state.credential_status(), "password saved securely");
    assert_eq!(state.forget(Secret::Password), None, "nothing goes before Apply");
    assert_eq!(state.credential_status(), "password is forgotten once applied");
    assert_eq!(state.phase(), DraftPhase::Dirty);
    let Some(BouncerEdit::Change { attributes, .. }) = state.bouncer_change() else {
        panic!("a change");
    };
    assert!(attributes.password.is_some_and(|password| password.is_empty()));

    state.discard();
    state.set_text(ConnectField::ServerPassword, "hunter2");
    assert_eq!(state.credential_status(), "password changed; apply to save securely");
    assert!(state.bouncer_change().is_some());
}

#[test]
fn removing_the_only_bouncer_takes_its_networks_and_starts_over() {
    let mut state = ConnectState::from_stored(&[stored(SOJU, "Soju", "fred")]);
    state.sync_bouncers(lists(vec![listed("42", "Libera")]));
    state.remove();
    assert_eq!(state.remove(), RemoveOutcome::Removed(SOJU.to_owned()));
    assert!(state.setup_required());
    let rows = state.rows();
    assert_eq!(rows.len(), 1, "only the new draft is left: {rows:?}");
    assert!(!rows[0].stored && !rows[0].behind_bouncer);
}

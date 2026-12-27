//! Remove in the Connect sheet: any saved network can go, the window moves to what is
//! left, and removing the last one starts the sheet over as on a first run.

use super::fixture::{self, SeededShell};
use crate::model::connect::ConnectField;

fn open_connect(ui: &mut SeededShell<'_>) {
    ui.cx.update(|window, cx| {
        ui.shell
            .update(cx, |shell, cx| shell.open_connect(window, cx));
    });
    ui.settle();
}

/// Arms Remove on the selected network, then removes it.
fn remove_selected(ui: &mut SeededShell<'_>) -> String {
    let removed = ui
        .shell
        .read_with(ui.cx, |shell, _| shell.connect.selected().to_owned());
    for _ in 0..2 {
        ui.cx.update(|window, cx| {
            ui.shell
                .update(cx, |shell, cx| shell.connect_remove(window, cx));
        });
        ui.settle();
    }
    removed
}

/// Every network but `kept` leaves its channels and closes its conversations.
fn close_all_but(ui: &mut SeededShell<'_>, kept: &str) {
    let others: Vec<(String, String, String)> = ui.shell.read_with(ui.cx, |shell, _| {
        shell
            .controller
            .conversations()
            .into_iter()
            .filter(|row| row.key.network_id != kept)
            .map(|row| {
                let nick = shell
                    .controller
                    .session(&row.key.network_id)
                    .map(|session| session.nick())
                    .unwrap_or_default();
                (
                    row.key.network_id.clone(),
                    row.key.normalized_target.clone(),
                    nick,
                )
            })
            .collect()
    });
    for (network, target, nick) in &others {
        if target.starts_with('#') {
            ui.inject(network, &format!(":{nick}!u@h PART {target}"));
        }
    }
    ui.shell.update(ui.cx, |shell, _| {
        for (network, target, _) in &others {
            assert!(
                shell.controller.close_conversation(network, target),
                "{network} {target} closes"
            );
        }
    });
    ui.settle();
}

fn saved_ids(ui: &SeededShell<'_>) -> Vec<String> {
    ui.shell.read_with(ui.cx, |shell, _| {
        shell
            .connect
            .saved()
            .iter()
            .map(|p| p.network_id.clone())
            .collect()
    })
}

#[gpui::test]
fn every_saved_network_can_be_removed_down_to_a_first_run(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    open_connect(&mut ui);
    let before = saved_ids(&ui);
    assert!(before.len() >= 2, "the demo saves two networks: {before:?}");

    let first = remove_selected(&mut ui);
    assert!(!saved_ids(&ui).contains(&first), "{first} is removed");
    assert!(
        !ui.selected_key().starts_with(&first),
        "the window moves off the removed network"
    );

    // The last one goes too, though no other network is left to show.
    let last = remove_selected(&mut ui);
    assert!(!saved_ids(&ui).contains(&last), "{last} is removed");
    assert!(saved_ids(&ui).is_empty(), "nothing is left");
    assert!(ui.connect_open(), "the sheet stays up, as on a first run");
    ui.shell.read_with(ui.cx, |shell, _| {
        assert!(
            shell.connect.setup_required(),
            "the sheet asks for a network again"
        );
        assert!(
            !shell.connect.selected().is_empty(),
            "the new draft has an id"
        );
    });
}

#[gpui::test]
fn removing_the_shown_network_shows_the_status_of_one_with_no_conversations(
    cx: &mut gpui::TestAppContext,
) {
    let mut ui = fixture::open(cx);
    open_connect(&mut ui);
    let shown = ui
        .shell
        .read_with(ui.cx, |shell, _| shell.connect.selected().to_owned());
    close_all_but(&mut ui, &shown);

    remove_selected(&mut ui);
    let left = saved_ids(&ui);
    assert_eq!(left.len(), 1, "one network is left: {left:?}");
    ui.shell.read_with(ui.cx, |shell, _| {
        assert_eq!(
            shell.status_network().as_deref(),
            Some(left[0].as_str()),
            "the window shows the Status of the network left"
        );
    });
}

#[gpui::test]
fn removing_another_network_keeps_the_status_on_screen(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    open_connect(&mut ui);
    ui.cx.update(|window, cx| {
        ui.shell.update(cx, |shell, cx| {
            assert!(shell.connect.add());
            shell.connect.set_text(ConnectField::Host, "irc.third.example");
            shell.connect.set_text(ConnectField::Nick, "fred");
            shell.connect_apply(window, cx);
        });
    });
    ui.settle();
    let ids = saved_ids(&ui);
    assert_eq!(ids.len(), 3, "{ids:?}");
    close_all_but(&mut ui, "");
    // Not the first network, which is where a window with nothing to show goes.
    let shown = ids[1].clone();
    ui.shell.update(ui.cx, |shell, _| {
        assert!(shell.controller.conversations().is_empty());
        shell.controller.open_status(&shown);
        assert!(shell.connect.select(&ids[2]) || shell.connect.selected() == ids[2]);
    });
    if !ui.connect_open() {
        open_connect(&mut ui);
    }

    assert_eq!(remove_selected(&mut ui), ids[2]);
    assert_eq!(saved_ids(&ui), ids[..2]);
    let after = ui.shell.read_with(ui.cx, |shell, _| shell.status_network());
    assert_eq!(after, Some(shown));
}

//! User scripts in the window: the right-click menu and the question sheet.

use std::time::Duration;

use gpui::MouseButton;

use crate::irc::command::ComposerSurface;
use crate::model::chords::Sheet;
use crate::scripting::host::ScriptHost;
use crate::scripting::tests::EngineThread;
use crate::storage::lists::MemoryBacking;
use crate::util::testdir::TempDir;

use super::fixture::{self, SeededShell, OMARCHY, WINDOW_WIDTH};

const SCRIPT: &str = r##"// @menu
// @ask
// @send here
function menu_nick_slap(e) { act(e.network, e.target, "slaps " + e.nick); }
function menu_nick_wave(e) { act(e.network, e.target, "waves at " + e.nick); }
function menu_channel_note(e) { ask("Which note?", "noted"); }
function noted(e) { act(e.network, e.target, "notes " + e.answer); }
"##;

fn frames(ui: &SeededShell) -> Vec<String> {
    ui.shell.read_with(ui.cx, |shell, _| {
        let transport = shell.controller.demo().unwrap().transport(OMARCHY).unwrap();
        transport.written_frames().iter().map(|frame| String::from_utf8_lossy(frame).into_owned()).collect()
    })
}

fn sheet(ui: &SeededShell) -> Option<Sheet> {
    ui.shell.read_with(ui.cx, |shell, _| shell.modal.as_ref().map(|modal| modal.sheet()))
}

/// Ticks until `done`. The script answers from a thread, in real time.
fn until(ui: &mut SeededShell, what: &str, done: impl Fn(&SeededShell) -> bool) {
    for _ in 0..4000 {
        if done(ui) {
            return;
        }
        ui.shell.update(ui.cx, |shell, cx| shell.tick(cx));
        ui.settle();
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("never: {what}");
}

fn wrote(ui: &SeededShell, text: &str) -> bool {
    frames(ui).iter().any(|frame| frame.contains(text))
}

fn with_script(ui: &mut SeededShell) -> TempDir {
    let dir = TempDir::new("window-scripts");
    std::fs::write(dir.path().join("fun.js"), SCRIPT).unwrap();
    let host = ScriptHost::new(dir.path().to_owned(), None, Box::new(EngineThread), Box::new(MemoryBacking::default()));
    ui.select("#omarchy");
    ui.shell.update(ui.cx, |shell, cx| {
        shell.controller.enable_scripts(host);
        shell.tick(cx);
        for _ in 0..2 {
            shell.controller.submit(ComposerSurface::Conversation, "/script allow fun");
        }
    });
    until(ui, "the script runs", |ui| {
        ui.shell.read_with(ui.cx, |shell, _| !shell.controller.script_menu(OMARCHY, "#omarchy", None).is_empty())
    });
    dir
}

/// The middle of a member row that is not the user's own.
fn member(ui: &SeededShell) -> (f32, f32, String) {
    ui.shell.read_with(ui.cx, |shell, _| {
        let own = shell.current_nick();
        let members = shell.controller.members();
        let index = members.iter().position(|member| member.nick != own).unwrap();
        let row = shell.members_scroll.bounds_for_item(index).unwrap().center();
        (row.x.into(), row.y.into(), members[index].nick.clone())
    })
}

#[gpui::test]
fn a_right_click_opens_nothing_without_a_script(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    ui.select("#omarchy");
    let (x, y, _) = member(&ui);
    let before = ui.selected_key();
    ui.mouse_down(x, y, MouseButton::Right);
    ui.keys("shift-f10");
    assert_eq!(sheet(&ui), None);
    assert_eq!(ui.selected_key(), before);
}

#[gpui::test]
fn a_script_menu_works_by_mouse_and_by_key(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    let _dir = with_script(&mut ui);
    let (x, y, nick) = member(&ui);
    ui.mouse_down(x, y, MouseButton::Right);
    assert_eq!(sheet(&ui), Some(Sheet::ScriptMenu));
    // A press elsewhere closes it and reaches nothing behind it.
    let before = ui.selected_key();
    ui.click(60., 124.);
    assert_eq!((sheet(&ui), ui.selected_key()), (None, before));

    ui.mouse_down(x, y, MouseButton::Right);
    ui.keys("down enter");
    assert_eq!(sheet(&ui), None);
    assert!(ui.composer_focused());
    until(&mut ui, "a wave", |ui| wrote(ui, &format!("waves at {nick}")));
    assert!(!wrote(&ui, "slaps"));

    // The keyboard opens the menu of the member under the cursor.
    ui.keys("secondary-shift-p");
    ui.keys("shift-f10");
    assert_eq!(sheet(&ui), Some(Sheet::ScriptMenu));
    ui.keys("escape");
    assert_eq!(sheet(&ui), None);
}

/// The answer to a question on screen goes to the copy that asked, or nowhere.
#[gpui::test]
fn an_edit_takes_the_question_on_screen_out_of_use(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    let dir = with_script(&mut ui);
    ui.keys("shift-f10 enter");
    until(&mut ui, "the question shows", |ui| sheet(ui) == Some(Sheet::ScriptQuestion));
    let status = |ui: &SeededShell, text: &str| {
        ui.shell.read_with(ui.cx, |shell, _| {
            shell.controller.status_lines(OMARCHY).iter().filter(|entry| entry.text.contains(text)).count()
        })
    };
    std::fs::write(dir.path().join("fun.js"), format!("{SCRIPT}// edited\n")).unwrap();
    until(&mut ui, "the edit runs", |ui| status(ui, "fun is running") == 2);
    // It stays open, so what the user is typing does not end up in the composer.
    ui.keys("t e n enter");
    assert_eq!(sheet(&ui), None);
    until(&mut ui, "the user hears why", |ui| status(ui, "nothing was done") == 1);
    assert!(!wrote(&ui, "notes"));
}

#[gpui::test]
fn a_question_waits_for_an_empty_composer(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    let _dir = with_script(&mut ui);
    let waits = |ui: &SeededShell| ui.shell.read_with(ui.cx, |shell, _| shell.controller.has_script_question());
    let open = |ui: &mut SeededShell| {
        ui.keys("shift-f10");
        assert_eq!(sheet(ui), Some(Sheet::ScriptMenu), "the open channel has a menu");
        ui.keys("enter");
    };

    open(&mut ui);
    ui.keys("h i");
    until(&mut ui, "a question waits", waits);
    ui.settle();
    assert_eq!(sheet(&ui), None, "a half-typed line keeps the question back");
    ui.keys("backspace backspace");
    until(&mut ui, "the question shows", |ui| sheet(ui) == Some(Sheet::ScriptQuestion));
    ui.keys("t e n enter");
    assert_eq!(sheet(&ui), None);
    until(&mut ui, "the answer arrives", |ui| wrote(ui, "notes ten"));

    open(&mut ui);
    until(&mut ui, "the question shows", |ui| sheet(ui) == Some(Sheet::ScriptQuestion));
    ui.click(WINDOW_WIDTH - 5., 5.);
    assert_eq!(sheet(&ui), None);
    until(&mut ui, "closing it is an answer", |ui| wrote(ui, "notes null"));
    assert!(ui.composer_focused());
}

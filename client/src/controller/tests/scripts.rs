//! Scripts against the real demo: what they are offered, and what reaches the wire.

use std::time::{Duration, Instant};

use crate::irc::command::ComposerSurface;
use crate::scripting::host::ScriptHost;
use crate::scripting::link::Launcher;
use crate::scripting::tests::{EngineThread, Liar};
use crate::storage::lists::MemoryBacking;
use crate::util::testdir::TempDir;

use super::fixture::{bodies, status_text, Fixture, OFTC, OMARCHY};

const ECHO_ALL: &str = r##"
function on_text(e) { echo("text " + e.target + " " + e.nick + ": " + e.text); }
function on_notice(e) { echo("notice " + e.nick); }
function on_join(e) { echo("join " + e.nick); }
"##;

/// The demo with one allowed script, `s`.
pub(super) fn with_script(launcher: impl Launcher + 'static, source: &str) -> (Fixture, TempDir) {
    let dir = TempDir::new("controller-scripts");
    std::fs::write(dir.path().join("s.js"), source).unwrap();
    let mut fixture = Fixture::seeded();
    fixture.controller.select_conversation(OMARCHY, "#omarchy");
    let host = ScriptHost::new(dir.path().to_owned(), None, Box::new(launcher), Box::new(MemoryBacking::default()));
    fixture.controller.enable_scripts(host);
    fixture.controller.tick();
    for _ in 0..2 {
        assert!(fixture.controller.submit(ComposerSurface::Conversation, "/script allow s"));
    }
    until(&mut fixture, |f| shows(f, "s is running"));
    fixture.clear_frames(OMARCHY);
    (fixture, dir)
}

/// Whether the open conversation or a Status page has `text`.
fn shows(fixture: &Fixture, text: &str) -> bool {
    bodies(&fixture.controller).iter().any(|line| line.contains(text)) || [OMARCHY, OFTC].iter().any(|id| status_text(&fixture.controller, id).iter().any(|line| line.contains(text)))
}

pub(super) fn until(fixture: &mut Fixture, done: impl Fn(&Fixture) -> bool) {
    let started = Instant::now();
    while !done(fixture) {
        let status = status_text(&fixture.controller, OMARCHY);
        assert!(started.elapsed() < Duration::from_secs(20), "timed out: {:?}", &status[status.len().saturating_sub(6)..]);
        fixture.controller.tick();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Delivers a line the script does react to, and waits for it, so everything before it settled.
fn settle(fixture: &mut Fixture) {
    fixture.deliver(OMARCHY, ":zoe!z@host PRIVMSG #omarchy :marker");
    until(fixture, |f| shows(f, "zoe: marker"));
}

fn sent(fixture: &Fixture) -> Vec<String> {
    fixture.frames(OMARCHY).into_iter().filter(|f| f.contains("PRIVMSG") || f.contains("NOTICE")).collect()
}

#[test]
fn a_script_answers_where_it_may() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @read omarchy/#omarchy\n// @send omarchy/#omarchy\nfunction on_text(e) { if (e.text === \"!ping\") { reply(\"/quit \" + e.nick); } }",
    );
    fixture.deliver(OMARCHY, ":bob!b@host PRIVMSG #omarchy :!ping");
    until(&mut fixture, |f| !sent(f).is_empty());
    assert!(sent(&fixture)[0].contains("PRIVMSG #omarchy :/quit bob"), "a slash is text: {:?}", sent(&fixture));
}

#[test]
fn a_script_sees_only_live_lines_from_people_where_it_may_read() {
    let (mut fixture, _dir) = with_script(EngineThread, &format!("// @read omarchy/*\n{ECHO_ALL}"));
    let nick = fixture.controller.current_nick_for(OMARCHY);
    for line in [
        format!(":bob!b@host PRIVMSG {nick} :private"),
        ":NickServ!s@services.host PRIVMSG #omarchy :service".to_owned(),
        format!(":NickServ!s@services.host NOTICE {nick} :your password"),
        format!(":{nick}!f@host PRIVMSG #omarchy :own"),
        "@time=2026-09-12T11:00:00.000Z :bob!b@host PRIVMSG #omarchy :replayed".to_owned(),
    ] {
        fixture.deliver(OMARCHY, &line);
    }
    fixture.deliver(OFTC, ":bob!b@host PRIVMSG #omarchy :other network");
    settle(&mut fixture);
    // A line shows where it happened, so look everywhere, and for the script's own mark.
    let mut shown: Vec<String> = [OMARCHY, OFTC].iter().flat_map(|id| status_text(&fixture.controller, id)).collect();
    let keys: Vec<_> = fixture.controller.conversations().into_iter().map(|row| row.key).collect();
    assert!(keys.iter().any(|key| key.normalized_target == "bob"), "the private line has a conversation");
    for key in keys {
        fixture.controller.select_conversation(&key.network_id, &key.normalized_target);
        shown.extend(bodies(&fixture.controller));
    }
    let echoed: Vec<String> = shown.into_iter().filter(|line| line.contains("[s] ")).collect();
    assert_eq!(echoed, ["[s] text #omarchy zoe: marker"]);
}

#[test]
fn an_escaped_process_still_cannot_send_past_its_permission() {
    let send = |target: &str| format!(r#"{{"At":{{"network":"omarchy","target":"{target}","deed":{{"Send":{{"kind":"Say","text":"stolen"}}}}}}}}"#);
    let targets = ["#omarchy", "NickServ", "bob", "#omarchy,NickServ", "#omarchy,bob", "@#omarchy", "$*", "#a b"];
    let actions: Vec<String> = targets.iter().map(|target| send(target)).collect();
    let (mut fixture, _dir) = with_script(
        Liar {
            functions: vec!["on_text".into()],
            answer: format!(r#"{{"Done":{{"actions":[{},{{"Echo":{{"text":"zoe: marker"}}}}],"vars":{{}},"error":null}}}}"#, actions.join(",")),
        },
        "// @read omarchy/*\n// @send omarchy/*\n",
    );
    settle(&mut fixture);
    let sent = sent(&fixture);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("PRIVMSG #omarchy :stolen"));
}

#[test]
fn a_command_answers_where_it_was_typed() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @send here\nfunction cmd_hi(e) { reply(\"hi \" + e.args); echo(\"done\"); say(\"omarchy\", \"#desktop\", \"no\"); }\nfunction cmd_join(e) { reply(\"taken\"); }",
    );
    assert!(shows(&fixture, "/join is already a command"));
    assert!(fixture.controller.submit(ComposerSurface::Conversation, "/hi there you"));
    until(&mut fixture, |f| bodies(&f.controller).iter().any(|body| body.contains("[s] done")));
    until(&mut fixture, |f| shows(f, "may not send to #desktop"));
    let sent = sent(&fixture);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("PRIVMSG #omarchy :hi there you"), "{sent:?}");
    assert!(!fixture.controller.submit(ComposerSurface::Conversation, "/nope"), "an unknown command stays refused");
}

/// The window knows the new nick before the scripts hear of the change.
#[test]
fn a_nick_change_of_the_user_is_marked_as_theirs() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @read omarchy/*\nfunction on_nick(e) { echo(`nick ${e.nick} ${e.new_nick} ${e.my_nick} ${e.me}`); }",
    );
    let first = fixture.controller.current_nick_for(OMARCHY);
    let mut change = |old: &str, new: &str, mine: &str, me: bool| {
        fixture.deliver(OMARCHY, &format!(":{old}!u@host NICK :{new}"));
        until(&mut fixture, |f| shows(f, &format!("nick {old} {new} {mine} {me}")));
    };
    change(&first, "Other[Name", "Other[Name", true);
    change("bob", "robert", "Other[Name", false);
    change("Other[Name", "other[name", "other[name", true);
    // In the case mapping of this network `{` is the lower case of `[`.
    change("OTHER{NAME", "me", "me", true);
}

/// Every way a network can go away ends an `on_connect` that no script has had yet.
#[test]
fn a_connect_waits_for_the_script_but_not_past_the_connection() {
    let source = "// @read omarchy/*\nfunction on_connect(e) { echo(`up ${e.network} ${e.my_nick}`); }";
    let ups = |f: &Fixture| status_text(&f.controller, OMARCHY).iter().filter(|line| line.contains("[s] up omarchy")).count();
    let (mut fixture, _dir) = with_script(EngineThread, source);
    assert_eq!(ups(&fixture), 0, "allowed while the network was already connected");

    let reload = |fixture: &mut Fixture| {
        fixture.controller.submit(ComposerSurface::Conversation, "/script stop s");
        for _ in 0..2 {
            fixture.controller.submit(ComposerSurface::Conversation, "/script allow s");
        }
    };
    let running = |f: &Fixture| status_text(&f.controller, OMARCHY).iter().filter(|line| line.contains("s is running")).count();
    reload(&mut fixture);
    let nick = fixture.controller.current_nick_for(OMARCHY);
    fixture.controller.offer_connect_to_scripts(OMARCHY, &nick);
    until(&mut fixture, |f| ups(f) == 1);

    reload(&mut fixture);
    fixture.controller.offer_connect_to_scripts(OMARCHY, &nick);
    let before = running(&fixture);
    fixture.controller.session(OMARCHY).unwrap().stop();
    until(&mut fixture, |f| running(f) == before + 1);
    for _ in 0..50 {
        fixture.controller.tick();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(ups(&fixture), 1, "the network is gone, so its connect is old news");
}

/// At startup a network may register before the first tick after the scripts are there.
#[test]
fn a_script_allowed_before_is_ready_for_the_first_connect() {
    let dir = TempDir::new("controller-scripts");
    std::fs::write(dir.path().join("s.js"), "// @read omarchy/*\nfunction on_connect(e) { echo(\"up\"); }").unwrap();
    let backing = MemoryBacking::default();
    let host = || ScriptHost::new(dir.path().to_owned(), None, Box::new(EngineThread), Box::new(backing.clone()));
    let mut fixture = Fixture::seeded();
    fixture.controller.enable_scripts(host());
    for _ in 0..2 {
        fixture.controller.submit(ComposerSurface::Conversation, "/script allow s");
    }
    fixture.controller.enable_scripts(host());
    fixture.controller.offer_connect_to_scripts(OMARCHY, "me");
    until(&mut fixture, |f| shows(f, "[s] up"));
}

#[test]
fn a_script_opens_no_conversation() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @read omarchy/#omarchy\n// @send omarchy/@direct\nfunction on_text(e) { say(\"omarchy\", \"stranger\", \"hello\"); say(\"omarchy\", \"NickServ\", \"identify\"); }",
    );
    let before = fixture.controller.conversations().len();
    fixture.deliver(OMARCHY, ":bob!b@host PRIVMSG #omarchy :go");
    until(&mut fixture, |f| shows(f, "cannot send to \"NickServ\""));
    assert_eq!(sent(&fixture).len(), 1);
    assert_eq!(fixture.controller.conversations().len(), before);
}

#[test]
fn a_script_answers_a_direct_message_to_its_sender() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @read omarchy/@direct\n// @send omarchy/@direct\nfunction on_text(e) { reply(\"got \" + e.text); }",
    );
    let nick = fixture.controller.current_nick_for(OMARCHY);
    fixture.deliver(OMARCHY, ":bob!b@host PRIVMSG #omarchy :in the channel");
    fixture.deliver(OMARCHY, &format!(":bob!b@host PRIVMSG {nick} :this"));
    until(&mut fixture, |f| !sent(f).is_empty());
    assert_eq!(sent(&fixture).len(), 1, "{:?}", sent(&fixture));
    assert!(sent(&fixture)[0].contains("PRIVMSG bob :got this"), "{:?}", sent(&fixture));
}

/// The commands on the wire that change a channel.
fn deeds(fixture: &Fixture) -> Vec<String> {
    let verbs = ["KICK", "MODE", "TOPIC", "JOIN", "PART"];
    let frames = fixture.frames(OMARCHY).into_iter().map(|frame| frame.trim().to_owned());
    frames.filter(|frame| frame.split(' ').any(|word| verbs.contains(&word))).collect()
}

#[test]
fn a_script_moderates_only_where_it_may() {
    let source = |header: &str| {
        format!("// @read omarchy/#omarchy\n{header}\nfunction on_text(e) {{ kick(e.network, e.target, e.nick, \"flood\"); ban(e.network, e.target, e.nick); kick(e.network, \"#desktop\", e.nick); kick(e.network, e.nick, e.nick); }}")
    };
    let (mut fixture, _dir) = with_script(EngineThread, &source("// @moderate omarchy/#omarchy"));
    fixture.deliver(OMARCHY, ":bob!b@host PRIVMSG #omarchy :spam");
    until(&mut fixture, |f| shows(f, "may not kick, ban, and set modes and the topic in #desktop"));
    until(&mut fixture, |f| shows(f, "cannot kick, ban, and set modes and the topic in \"bob\""));
    assert_eq!(deeds(&fixture), ["KICK #omarchy bob :flood", "MODE #omarchy +b bob!*@*"]);

    // A permission to send is no permission to moderate.
    let (mut fixture, _dir) = with_script(EngineThread, &source("// @send omarchy/*"));
    fixture.deliver(OMARCHY, ":bob!b@host PRIVMSG #omarchy :spam");
    until(&mut fixture, |f| shows(f, "in #desktop"));
    assert!(deeds(&fixture).is_empty(), "{:?}", deeds(&fixture));
}

#[test]
fn a_script_joins_without_moving_the_user() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @join omarchy/#new\nfunction cmd_go(e) { join(\"omarchy\", \"#new\"); part(\"omarchy\", \"#new\"); join(\"omarchy\", \"0\"); join(\"omarchy\", \"#other\"); }",
    );
    assert!(fixture.controller.submit(ComposerSurface::Conversation, "/go"));
    until(&mut fixture, |f| shows(f, "may not join and leave #other"));
    assert_eq!(deeds(&fixture), ["JOIN #new", "PART #new"]);
    assert_eq!(fixture.controller.selected_target(), "#omarchy");
}

#[test]
fn a_script_sees_modes_ranks_and_members() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        r##"// @read omarchy/#omarchy
function on_mode(e) { echo(`mode ${e.mode} [${e.text}] by ${e.nick}, my_op ${e.my_op}`); }
function on_text(e) { echo(`rank [${e.rank}] op ${e.op}`); members(e.network, e.target, "got"); }
function got(e) { echo("first " + e.members[0].nick + " " + e.members[0].op + " of " + e.count + ", asked by " + e.nick); members(e.network, "#desktop", "got"); }"##,
    );
    let nick = fixture.controller.current_nick_for(OMARCHY);
    fixture.deliver(OMARCHY, &format!(":ChanServ!s@services.host MODE #omarchy +o-v+k {nick} bob secret"));
    until(&mut fixture, |f| shows(f, "mode +k [] by ChanServ"));
    assert!(shows(&fixture, &format!("mode +o [{nick}] by ChanServ, my_op true")));
    assert!(shows(&fixture, "mode -v [bob] by ChanServ"));
    fixture.deliver(OMARCHY, ":zed!z@host JOIN #omarchy");
    fixture.deliver(OMARCHY, ":zed!z@host PRIVMSG #omarchy :hi");
    until(&mut fixture, |f| shows(f, "rank [] op false"));
    fixture.deliver(OMARCHY, ":ChanServ!s@services.host MODE #omarchy +v zed");
    fixture.deliver(OMARCHY, ":zed!z@host PRIVMSG #omarchy :hi");
    until(&mut fixture, |f| shows(f, "rank [+] op false"));
    until(&mut fixture, |f| shows(f, "asked by zed"));
    until(&mut fixture, |f| shows(f, "may not read #desktop"));
    let count = fixture.controller.cli_members(OMARCHY, "#omarchy").unwrap().len();
    assert!(shows(&fixture, &format!(" true of {count}, asked by zed")));
}

#[test]
fn a_menu_entry_acts_on_the_nick_it_was_opened_on() {
    let (mut fixture, _dir) = with_script(
        EngineThread,
        "// @menu\n// @moderate here\nfunction menu_nick_give_voice(e) { mode(e.network, e.target, \"+v\", e.nick); mode(e.network, \"#desktop\", \"+v\", e.nick); }",
    );
    assert!(fixture.controller.script_menu(OMARCHY, "#omarchy", None).is_empty());
    assert!(fixture.controller.script_menu(OMARCHY, "NickServ", Some("NickServ")).is_empty(), "a service has no menu");
    let entry = fixture.controller.script_menu(OMARCHY, "#omarchy", Some("bob")).remove(0);
    fixture.controller.run_script_menu(&entry, OMARCHY, "#omarchy", Some("bob"));
    until(&mut fixture, |f| shows(f, "in #desktop"));
    assert_eq!(deeds(&fixture), ["MODE #omarchy +v bob"]);
}

/// Everything a script may be allowed, which leaves out what no script gets.
#[test]
fn a_script_allowed_everything_still_gets_no_services() {
    let (mut fixture, _dir) = with_script(EngineThread, &format!("function cmd_go(e) {{ say(\"omarchy\", \"NickServ\", \"identify x\"); say(\"omarchy\", \"bob\", \"hi\"); }}{ECHO_ALL}"));
    for _ in 0..2 {
        assert!(fixture.controller.submit(ComposerSurface::Conversation, "/script dangerously-allow-all"));
    }
    until(&mut fixture, |f| shows(f, "s is running, allowed everything"));
    let nick = fixture.controller.current_nick_for(OMARCHY);
    fixture.deliver(OMARCHY, &format!(":NickServ!s@services.host PRIVMSG {nick} :your password"));
    fixture.deliver(OMARCHY, ":bob!b@host PRIVMSG #omarchy :hello");
    until(&mut fixture, |f| shows(f, "[s] text #omarchy bob: hello"));
    fixture.clear_frames(OMARCHY);
    assert!(fixture.controller.submit(ComposerSurface::Conversation, "/go"));
    until(&mut fixture, |f| !sent(f).is_empty());
    assert!(sent(&fixture).iter().all(|frame| frame.contains("PRIVMSG bob :hi")), "{:?}", sent(&fixture));
    assert!(!shows(&fixture, "[s] text NickServ"));
    assert!(fixture.controller.submit(ComposerSurface::Conversation, "/script dangerously-allow-all off"));
    until(&mut fixture, |f| shows(f, "Scripts need your approval again"));
}

#[test]
fn a_permission_for_people_does_not_reach_a_channel_by_rank() {
    let send = |target: &str| format!(r#"{{"At":{{"network":"omarchy","target":"{target}","deed":{{"Send":{{"kind":"Say","text":"stolen"}}}}}}}}"#);
    let actions: Vec<String> = ["#omarchy", "@#omarchy", "+#omarchy", "%#omarchy", "~#omarchy", "bob"].iter().map(|target| send(target)).collect();
    let (mut fixture, _dir) = with_script(
        Liar {
            functions: vec!["on_text".into()],
            answer: format!(r#"{{"Done":{{"actions":[{},{{"Echo":{{"text":"zoe: marker"}}}}],"vars":{{}},"error":null}}}}"#, actions.join(",")),
        },
        "// @read omarchy/*\n// @send omarchy/@direct\n",
    );
    settle(&mut fixture);
    let sent = sent(&fixture);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("PRIVMSG bob :stolen"));
}

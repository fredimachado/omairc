//! `omairc script test`: what a test of a script reports, and that it stays off every network.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::controller::scripttrial::run;
use crate::scripting::link::{Launcher, Link};
use crate::scripting::tests::{link_to, EngineThread};
use crate::util::testdir::TempDir;

fn test_named(name: &str, source: &str, plan: Value) -> Result<Value, String> {
    let dir = TempDir::new("script-trial");
    let path = dir.path().join(name);
    std::fs::write(&path, source).unwrap();
    // A neighbor in the same folder must not run.
    std::fs::write(dir.path().join("other.js"), "// @read Libera/*\nfunction on_text(e) { echo(\"other\"); }").unwrap();
    run(&path, serde_json::from_value(plan).map_err(|error| error.to_string())?, Box::new(EngineThread), rest)
}

fn rest() {
    std::thread::sleep(Duration::from_millis(1));
}

fn test(source: &str, plan: Value) -> Value {
    test_named("s.js", source, plan).unwrap()
}

/// Runs `steps`, and returns what each of them did, without the connection.
fn steps(source: &str, steps: Value) -> Vec<Value> {
    let report = test(source, json!({ "steps": steps }));
    report["steps"].as_array().unwrap()[1..].to_vec()
}

#[test]
fn a_script_runs_unchanged_on_the_networks_it_names() {
    let source = "// @read Libera/#dev\n// @send Libera/#dev\n// @send OFTC/@direct\n\
        function on_text(e) { reply(`${e.nick} ${e.rank}${e.op} ${e.my_nick} ${e.my_op}`); say(\"OFTC\", \"ann\", \"psst\"); }\n\
        function on_connect(e) {}";
    let report = test(source, json!({ "steps": [{
        "server": ":cat!c@host PRIVMSG #dev :hi",
        "expect": { "sent": ["Libera PRIVMSG #dev :cat +false me true", "OFTC PRIVMSG ann :psst"], "shown": [] },
    }] }));
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["functions"], json!(["on_connect", "on_text"]));
    assert_eq!(report["may"].as_array().unwrap().len(), 3);
    assert_eq!(report["world"], json!([
        { "network": "Libera", "my_nick": "me", "channels": { "#dev": ["@me", "@ann", "bob", "+cat"] } },
        { "network": "OFTC", "my_nick": "me", "channels": { "#test": ["@me", "@ann", "bob", "+cat"] } },
    ]));
}

#[test]
fn a_script_loads_before_the_network_connects() {
    let report = test("// @read n/*\n// @send n/*\nfunction on_connect(e) { say(e.network, \"#test\", `${e.network_name} ${e.network === \"n\"}`); }", json!({}));
    assert_eq!(report["steps"][0]["sent"], json!(["n PRIVMSG #test :n false"]), "an id is not a name: {report}");
}

#[test]
fn time_skips_through_every_timer() {
    let source = "// @send here\nlet n = 0;\n\
        function cmd_go(e) { timer(\"t\", 60, \"tick\"); echo(String(e.time)); }\n\
        function tick(e) { n += 1; echo(`tick ${n}`); if (n < 3) timer(\"t\", 60, \"tick\"); }\n\
        function cmd_now(e) { echo(String(e.time)); }";
    let got = steps(source, json!([{ "type": "/go" }, { "wait": 59 }, { "wait": 86_400 }, { "type": "/now" }]));
    assert_eq!(got[1]["shown"], json!([]));
    assert_eq!(got[2]["shown"], json!(["test/#test [s] tick 1", "test/#test [s] tick 2", "test/#test [s] tick 3"]));
    let time = |step: &Value| step["shown"][0].as_str().unwrap().rsplit(' ').next().unwrap().parse::<i64>().unwrap();
    assert!((86_459..86_480).contains(&(time(&got[3]) - time(&got[0]))));
    let taken = test("function cmd_time(e) {}", json!({}));
    assert!(taken["ok"] == false && taken["steps"][0]["errors"][0].as_str().unwrap().contains("/time is already a command"));
    let forever = "function cmd_go(e) { timer(\"t\", 1, \"cmd_go\"); }";
    assert!(steps(forever, json!([{ "type": "/go" }, { "wait": 5000 }]))[1]["failed"].as_str().unwrap().contains("1000 timers"));
}

#[test]
fn web_pages_come_only_from_the_test() {
    let source = "// @web api.example.com\nfunction cmd_get(e) { web_get(`https://api.example.com/${e.args}`, \"got\"); }\n\
        function got(e) { echo(`${e.status} ${e.body} ${e.error}`); }";
    let report = test(source, json!({
        "web": {
            "https://api.example.com/rate?*": { "body": { "rate": 1.5 } },
            "https://api.example.com/gone": { "status": 404, "body": "no" },
            "https://api.example.com/down": { "error": "timed out" },
        },
        "steps": [{ "type": "/get rate?x=1" }, { "type": "/get gone" }, { "type": "/get down" }, { "type": "/get other" }],
    }));
    let shown: Vec<&str> = report["steps"].as_array().unwrap()[1..].iter().map(|step| step["shown"][0].as_str().unwrap()).collect();
    assert!(shown[0].contains("200 {\"rate\":1.5}") && shown[1].contains("404 no"), "{shown:?}");
    assert!(shown[2].contains("timed out") && shown[3].contains("no page for this address"), "{shown:?}");
    assert_eq!(report["steps"][4]["web"], json!(["https://api.example.com/other"]));
}

#[test]
fn menus_and_questions_wait_for_the_user() {
    let source = "// @menu\n// @ask\n// @moderate here\n\
        function menu_nick_kick_out(e) { confirm(`Kick ${e.nick}?`, \"sure\"); }\n\
        function sure(e) { if (e.answer) kick(e.network, e.target, e.nick, \"bye\"); }\n\
        function cmd_name(e) { ask(\"Name?\", \"named\"); }\nfunction named(e) { echo(String(e.answer)); }";
    let got = steps(source, json!([
        { "menu": "Kick out", "nick": "bob", "expect": { "question": "Kick *?", "sent": [] } },
        { "answer": true, "expect": { "sent": ["test KICK #test bob :bye"] } },
        { "type": "/name" },
        { "answer": null, "expect": { "shown": ["test/#test [[]s] null"] } },
        { "answer": "x" },
        { "menu": "Nope", "nick": "bob" },
        { "type": "/name" },
        { "answer": true },
    ]));
    assert!(got[0]["failed"].is_null() && got[1]["failed"].is_null(), "{got:?}");
    assert_eq!(got[3]["shown"], json!(["test/#test [s] null"]));
    assert!(got[3]["failed"].as_str().unwrap().contains("shown: expected"), "only * is special");
    assert!(got[4]["failed"].as_str().unwrap().contains("asked nothing"));
    assert!(got[5]["failed"].as_str().unwrap().contains("Kick out"), "it lists what there is");
    assert!(got[7]["failed"].as_str().unwrap().contains("with text"));
}

#[test]
fn a_mistake_always_fails_the_step() {
    let source = "// @read n/#a\nfunction on_text(e) { if (e.text === \"x\") nope(); else reply(\"hi\"); }";
    let line = |text: &str| format!(":bob!b@host PRIVMSG #a :{text}");
    let report = test(source, json!({ "steps": [
        { "server": line("x") },
        { "server": line("x"), "expect": { "errors": ["s: *nope*"] } },
        { "server": line("y"), "expect": { "errors": ["s: it may not send to #a"], "sent": [] } },
        { "server": line("y"), "expect": { "errors": [] } },
    ] }));
    assert_eq!(report["ok"], false);
    let failed: Vec<bool> = report["steps"].as_array().unwrap().iter().map(|step| !step["failed"].is_null()).collect();
    assert_eq!(failed, [false, true, false, false, true], "{report}");
}

/// Lines past the limit are lost, so each step that loses one must say so.
#[test]
fn each_step_reports_the_send_limit() {
    let hello = json!({ "server": ":bob!b@host PRIVMSG #a :hi" });
    let source = "// @read n/#a\n// @send n/#a\nfunction on_text(e) { for (let i = 0; i < 4; i++) reply(\"hi\"); }";
    let got = steps(source, json!([hello, hello, hello, { "wait": 60 }, hello]));
    let failed: Vec<bool> = got.iter().map(|step| !step["failed"].is_null()).collect();
    assert_eq!(failed, [false, true, true, false, false], "{got:?}");
}

#[test]
fn services_stay_out_of_reach_in_a_test_too() {
    let got = steps(
        "// @read n/@direct\n// @send n/@direct\nfunction on_text(e) { echo(e.text); }\nfunction cmd_go(e) { say(\"n\", \"NickServ\", \"identify x\"); }",
        json!([{ "server": ":NickServ!s@services.host PRIVMSG me :your password" }, { "type": "/go" }, { "server": ":bob!b@h PRIVMSG me :hi" }]),
    );
    assert_eq!((&got[0]["shown"], &got[1]["sent"]), (&json!([]), &json!([])));
    assert_eq!(got[1]["errors"].as_array().unwrap().len(), 1);
    assert_eq!(got[2]["shown"], json!(["n/bob [s] hi"]));
}

#[test]
fn a_script_that_cannot_run_says_why() {
    let error = |name: &str, source: &str, plan: Value| test_named(name, source, plan).unwrap_err();
    assert!(error("s.js", "// @sned n/#a", json!({})).contains("@sned"));
    assert!(error("s.js", "function (", json!({})).contains("(line 1)"));
    assert!(error("My Script.js", "", json!({})).contains("a-z"));
    assert!(error("s.js", "", json!({ "steps": [{ "typ": "/x" }] })).contains("typ"));
    assert!(run(Path::new("missing.js"), Default::default(), Box::new(EngineThread), rest).unwrap_err().contains("missing.js"));
    let got = steps("function cmd_go(e) {}", json!([{}, { "type": "a", "wait": 1 }, { "type": "a", "network": "x" }, { "type": "a", "in": "dan" }, { "server": "a\nb" }]));
    assert!(got.iter().all(|step| !step["failed"].is_null()), "{got:?}");
}

/// The guide is what an agent knows, so it must name all there is.
#[test]
fn the_guide_names_every_call_and_event() {
    let guide = crate::desktop::scriptcli::guide();
    let listed = steps(
        "function cmd_all(e) { echo(Object.getOwnPropertyNames(globalThis).filter(f => typeof globalThis[f] === \"function\" && f === f.toLowerCase()).join(\" \")); }",
        json!([{ "type": "/all" }]),
    );
    let line = listed[0]["shown"][0].as_str().unwrap().split_once("] ").unwrap().1.to_owned();
    let calls: Vec<&str> = line.split(' ').filter(|call| !["escape", "unescape", "cmd_all"].contains(call)).collect();
    assert!(calls.len() > 20, "{calls:?}");
    for call in calls {
        assert!(guide.contains(&format!("`{call}(")), "the guide does not name {call}");
    }
    let source = include_str!("../scripts.rs");
    for event in source.split('"').filter(|word| word.starts_with("on_") && !word.contains(' ')) {
        assert!(guide.contains(&format!("`{event}(e)`")), "the guide does not name {event}");
    }
}

/// Whether each step, without the connection, failed. The report as a whole fails with any of them.
fn failures(report: &Value) -> Vec<bool> {
    let failed: Vec<bool> = report["steps"].as_array().unwrap().iter().map(|step| !step["failed"].is_null()).collect();
    assert_eq!(report["ok"], !failed.contains(&true), "{report}");
    failed[1..].to_vec()
}

#[test]
fn a_line_the_composer_refuses_fails_its_step() {
    let nothing = json!({ "sent": [], "shown": [] });
    let report = test("function cmd_pingpong(e) {}", json!({ "steps": [
        { "type": "/pingpon", "expect": nothing },
        { "type": "/nick", "expect": nothing },
        { "type": " " },
        { "type": "/pingpong", "expect": nothing },
        { "server": "NONSENSE from the server", "expect": nothing },
    ] }));
    assert_eq!(failures(&report), [true, true, true, false, false], "{report}");
    assert!(report["steps"][1]["failed"].as_str().unwrap().contains("Unknown command: /pingpon"), "{report}");
}

#[test]
fn an_expected_question_is_left_out_null_or_text() {
    let source = "// @ask\nfunction cmd_go(e) { confirm(\"Proceed?\", \"done\"); }\nfunction cmd_silent(e) {}\nfunction done(e) {}";
    let question = |wanted: Value| json!({ "question": wanted });
    let report = test(source, json!({ "steps": [
        { "type": "/silent", "expect": {} },
        { "type": "/silent", "expect": question(Value::Null) },
        { "type": "/silent", "expect": question(json!("*")) },
        { "type": "/go", "expect": question(Value::Null) },
        { "wait": 0, "expect": question(json!("Pro*")) },
        { "wait": 0, "expect": question(json!("Other?")) },
        { "wait": 0, "expect": {} },
        { "answer": true, "expect": question(Value::Null) },
        { "type": "/go" },
        { "answer": null, "expect": question(Value::Null) },
    ] }));
    assert_eq!(failures(&report), [false, false, true, true, false, true, false, false, false, false], "{report}");
    for wrong in [json!(false), json!(1), json!(["Proceed?"])] {
        assert!(test_named("s.js", source, json!({ "steps": [{ "wait": 0, "expect": question(wrong) }] })).is_err());
    }
}

/// Status and a conversation both drop their oldest lines at 2000.
#[test]
fn no_line_is_lost_or_told_twice_when_a_log_is_full() {
    let fill = "let runs = 0, row = 0;\n\
        function fill() { for (let i = 0; i < 19; i++) echo(`row ${row++}`); if (++runs < 110) timer(\"fill\", 1, \"fill\"); }\n\
        function cmd_go(e) { throw new Error(\"after rollover\"); }\nfunction cmd_silent(e) {}\n";
    let check = |start: &str, first: Value, place: &str| {
        let report = test(&format!("// @read n/*\n{fill}{start}"), json!({ "steps": [first, { "wait": 130 }, { "type": "/silent" }, { "type": "/go" }] }));
        let rows: Vec<Value> = (0..2090).map(|row| json!(format!("{place} [s] row {row}"))).collect();
        assert_eq!(report["steps"][2]["shown"], json!(rows));
        assert_eq!(report["steps"][3]["shown"], json!([]));
        assert!(report["steps"][4]["errors"][0].as_str().unwrap().contains("after rollover"), "{}", report["steps"][4]);
        assert_eq!(failures(&report), [false, false, false, true]);
    };
    check("function on_connect(e) { timer(\"fill\", 1, \"fill\"); }", json!({ "wait": 0 }), "n/Status");
    check("function cmd_start(e) { timer(\"fill\", 1, \"fill\"); }", json!({ "type": "/start" }), "n/#test");
}

#[test]
fn a_direct_message_opened_again_still_shows_its_lines() {
    let hello = json!({ "server": ":bob!b@h PRIVMSG me :hi" });
    let source = "// @read n/@direct\nfunction on_text(e) { echo(e.text); }";
    let got = steps(source, json!([hello, hello, { "type": "/close", "in": "bob" }, hello]));
    assert_eq!(got[3]["shown"], json!(["n/bob [s] hi"]), "{got:?}");
}

/// A nick change moves the rows of a direct message, or adds them to the one the new nick has.
#[test]
fn a_nick_change_shows_no_old_line_again() {
    let source = "// @read n/@direct\nfunction on_text(e) { echo(e.text); echo(e.text); }";
    let from = |nick: &str, line: &str| json!({ "server": format!(":{nick}!b@h {line}") });
    let twice = |place: &str| json!([format!("n/{place} [s] same"), format!("n/{place} [s] same")]);
    let (hello, renamed) = (from("bob", "PRIVMSG me :same"), from("bob", "NICK :robert"));
    let fresh = from("robert", "PRIVMSG me :same");

    let got = steps(source, json!([hello, renamed, fresh, fresh]));
    let shown: Vec<&Value> = got.iter().map(|step| &step["shown"]).collect();
    assert_eq!(shown, [&twice("bob"), &json!([]), &twice("robert"), &twice("robert")], "moved");

    let got = steps(source, json!([hello, fresh, renamed, fresh]));
    let shown: Vec<&Value> = got.iter().map(|step| &step["shown"]).collect();
    assert_eq!(shown, [&twice("bob"), &twice("robert"), &json!([]), &twice("robert")], "merged");
}

#[test]
fn a_sent_line_keeps_the_space_at_its_end() {
    let source = "// @send here\nfunction cmd_say(e) { reply(\"hello  \"); }\nfunction cmd_tell(e) { notice(e.network, e.target, \"hello\\t\"); }";
    let step = |command: &str, line: &str| json!({ "type": command, "expect": { "sent": [line] } });
    let report = test(source, json!({ "steps": [
        step("/say", "test PRIVMSG #test :hello  "),
        step("/say", "test PRIVMSG #test :hello"),
        step("/tell", "test NOTICE #test :hello\t"),
        step("/tell", "test NOTICE #test :hello"),
    ] }));
    assert_eq!(failures(&report), [false, true, false, true], "{report}");
}

#[test]
fn lines_to_several_networks_keep_their_order() {
    let source = "// @send Alpha/@direct\n// @send Zulu/@direct\nfunction cmd_go(e) { say(\"Zulu\", \"bob\", \"one\"); say(\"Alpha\", \"bob\", \"two\"); say(\"Zulu\", \"bob\", \"three\"); }";
    let (one, two, three) = ("Zulu PRIVMSG bob :one", "Alpha PRIVMSG bob :two", "Zulu PRIVMSG bob :three");
    let report = test(source, json!({ "steps": [
        { "type": "/go", "expect": { "sent": [one, two, three] } },
        { "wait": 60, "expect": { "sent": [] } },
        { "type": "/go", "expect": { "sent": [two, one, three] } },
    ] }));
    assert_eq!(report["steps"][0]["sent"], json!([]), "connecting is not the script's doing");
    assert_eq!(failures(&report), [false, false, true], "{report}");
}

#[test]
fn a_wait_runs_the_timers_due_at_its_very_end() {
    let source = "function cmd_go(e) { timer(\"a\", 1, \"first\"); }\n\
        function first(e) { echo(\"first\"); timer(\"b\", 1, \"second\"); }\nfunction second(e) { echo(\"second\"); }";
    let (first, second) = ("test/#test [s] first", "test/#test [s] second");
    let got = steps(source, json!([{ "type": "/go" }, { "wait": 2 }, { "wait": 1 }]));
    assert_eq!((&got[1]["shown"], &got[2]["shown"]), (&json!([first, second]), &json!([])), "{got:?}");
    let got = steps(source, json!([{ "type": "/go" }, { "wait": 1 }, { "wait": 1 }]));
    assert_eq!((&got[1]["shown"], &got[2]["shown"]), (&json!([first]), &json!([second])), "{got:?}");

    let together = "function cmd_go(e) { for (const name of [\"b\", \"a\", \"c\"]) timer(name, 5, name); echo(String(e.time)); }\n\
        function a(e) { echo(\"a\"); }\nfunction b(e) { echo(\"b\"); }\nfunction c(e) { echo(\"c\"); }\nfunction cmd_now(e) { echo(String(e.time)); }";
    let got = steps(together, json!([{ "type": "/go" }, { "wait": 4 }, { "wait": 1 }, { "type": "/now" }]));
    let time = |step: &Value| step["shown"][0].as_str().unwrap().rsplit(' ').next().unwrap().parse::<i64>().unwrap();
    assert_eq!(got[1]["shown"], json!([]));
    assert_eq!(got[2]["shown"], json!(["test/#test [s] a", "test/#test [s] b", "test/#test [s] c"]));
    assert_eq!(time(&got[3]) - time(&got[0]), 5);
}

#[test]
fn the_limit_on_timers_counts_the_ones_due_together() {
    let source = "function cmd_go(e) { for (let i = 0; i < 10; i++) timer(`t${i}`, 1, \"tick\"); }\n\
        let ran = 0;\nfunction tick(e) { timer(`t${ran++ % 10}`, 1, \"tick\"); }";
    let got = steps(source, json!([{ "type": "/go" }, { "wait": 100 }, { "wait": 101 }]));
    let failed: Vec<bool> = got.iter().map(|step| !step["failed"].is_null()).collect();
    assert_eq!(failed, [false, false, true], "{got:?}");
}

#[test]
fn a_network_may_be_named_like_an_id() {
    let names = ["Alpha", "network-1", "network-2", "network-3"];
    let header: String = names.iter().map(|name| format!("// @read {name}/#a\n// @send {name}/#a\n")).collect();
    let source = format!("{header}function on_text(e) {{ echo(e.network_name); say(e.network, \"#a\", \"by id\"); say(e.network_name, \"#a\", \"by name\"); }}");
    let plan: Vec<Value> = names.iter().map(|name| json!({ "network": name, "server": ":bob!b@host PRIVMSG #a :hi" })).collect();
    let report = test(&source, json!({ "steps": plan }));
    for (step, name) in report["steps"].as_array().unwrap()[1..].iter().zip(names) {
        assert_eq!(step["shown"], json!([format!("{name}/#a [s] {name}")]), "{report}");
        // Five lines at once is the most, so the last networks lose some.
        if name != "network-2" && name != "network-3" {
            assert_eq!(step["sent"], json!([format!("{name} PRIVMSG #a :by id"), format!("{name} PRIVMSG #a :by name")]), "{report}");
        }
    }
}

#[test]
fn an_open_question_stays_until_it_is_answered() {
    let source = "// @ask\n// @menu\n// @read test/*\nfunction cmd_go(e) { ask(e.args, \"done\"); }\nfunction menu_channel_wave(e) { echo(\"wave\"); }\n\
        function on_text(e) { echo(e.text); }\n\
        function done(e) { echo(`${e.args} ${e.answer}`); if (e.answer === \"more\") ask(\"third\", \"done\"); }";
    let report = test(source, json!({ "steps": [
        { "type": "/go first" },
        { "type": "/go second", "expect": { "question": "first" } },
        { "menu": "Wave", "expect": { "shown": [], "question": "first" } },
        { "answer": true, "expect": { "question": "first" } },
        { "server": ":bob!b@h PRIVMSG #test :hi", "expect": { "shown": ["test/#test * hi"], "question": "first" } },
        { "wait": 90, "expect": { "question": "first" } },
        { "answer": "more", "expect": { "shown": ["test/#test * first more"], "question": "third" } },
        { "answer": "yes", "expect": { "shown": ["test/#test * first yes"], "question": null } },
        { "type": "/go second", "expect": { "question": "second" } },
    ] }));
    assert_eq!(failures(&report), [false, true, true, true, false, false, false, false, false], "{report}");
    for step in [2, 3, 4] {
        assert_eq!(report["steps"][step]["question"], "first", "{report}");
    }
    assert!(report["steps"][2]["failed"].as_str().unwrap().contains("\"first\" is open"), "{report}");
}

#[test]
fn a_menu_opens_only_on_who_is_there() {
    let source = "// @menu\nfunction menu_nick_wave(e) { echo(`${e.nick} in ${e.target}`); }\nfunction menu_channel_wave(e) { echo(`all of ${e.target}`); }";
    let wave = |nick: &str| json!({ "menu": "Wave", "nick": nick });
    let report = test(source, json!({ "steps": [
        wave("nobody"),
        wave("BOB"),
        { "menu": "Wave", "in": "#TEST" },
        { "server": ":bob!b@h PART #test" },
        wave("bob"),
        { "server": ":Dan[x]!d@h PRIVMSG me :hi" },
        { "menu": "Wave", "in": "dan{X}" },
        { "menu": "Wave", "in": "Dan[x]", "nick": "dan[x]" },
        { "menu": "Wave", "in": "Dan[x]", "nick": "ann" },
    ] }));
    assert_eq!(failures(&report), [true, false, false, false, true, false, false, false, true], "{report}");
    let shown = |step: usize| &report["steps"][step]["shown"];
    assert_eq!(shown(1), &json!([]));
    assert_eq!(shown(2), &json!(["test/#test [s] bob in #test"]));
    assert_eq!(shown(3), &json!(["test/#test [s] all of #test"]));
    assert_eq!(shown(7), &json!(["test/dan{x} [s] Dan[x] in Dan[x]"]), "a direct message has the menu of its nick");
    assert_eq!(shown(7), shown(8));
}

#[test]
fn a_nick_change_is_reported_once() {
    let report = test("// @read test/*\nfunction on_nick(e) { echo(e.new_nick); }", json!({ "steps": [
        { "type": "/nick zoe", "expect": { "sent": ["test NICK zoe"], "shown": ["test/Status * zoe"] } },
        { "wait": 1, "expect": { "sent": [] } },
    ] }));
    assert_eq!(report["steps"][0]["sent"], json!([]), "registering is not the user's doing");
    assert_eq!(failures(&report), [false, false], "{report}");
}

/// Loads like a script with `/go`, then never answers.
struct Hangs;

impl Launcher for Hangs {
    fn launch(&self, _: &str) -> std::io::Result<Link> {
        link_to(|input, mut output| {
            let _ = output.write_all(b"{\"Loaded\":{\"functions\":[\"cmd_go\"]}}\n");
            // Until the test has ended.
            let _ = std::io::copy(&mut { input }, &mut std::io::sink());
        })
    }
}

/// The time of a test stands still, but not for the script's process.
#[test]
fn a_script_that_hangs_is_stopped() {
    let dir = TempDir::new("script-trial");
    let path = dir.path().join("s.js");
    std::fs::write(&path, "").unwrap();
    let started = Instant::now();
    let plan = serde_json::from_value(json!({ "steps": [{ "type": "/go" }] })).unwrap();
    let report = run(&path, plan, Box::new(Hangs), rest).unwrap();
    assert!(report["steps"][1]["errors"][0].as_str().unwrap().contains("took too long"), "{report}");
    assert!(report["ok"] == false && started.elapsed() < Duration::from_secs(30), "{report}");
}

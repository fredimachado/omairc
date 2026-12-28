//! `omairc script test`: what a test of a script reports, and that it stays off every network.

use std::path::Path;

use serde_json::{json, Value};

use crate::controller::scripttrial::run;
use crate::scripting::tests::EngineThread;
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
    std::thread::sleep(std::time::Duration::from_millis(1));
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

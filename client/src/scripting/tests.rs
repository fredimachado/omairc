//! The interpreter under hostile scripts, the approval rules, and the host against a process
//! that lies. `EngineThread` runs the real loop on a thread. `tests/script_sandbox.rs` covers
//! the real process.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::irc::casemapping::IrcCaseMapping;
use crate::storage::lists::MemoryBacking;
use crate::util::testdir::TempDir;

use super::engine;
use super::host::{MenuPlace, Origin, Request, ScriptHost};
use super::link::{Launcher, Link, WebReply};
use super::permission::{allows, parse_header, Access, Place, PlaceKind, Rule, Scope};
use super::protocol::{Action, AskKind, Deed, Fields, FromScript, SendKind, ToScript};

/// Runs scripts with the real interpreter loop on a thread.
pub(crate) struct EngineThread;

impl Launcher for EngineThread {
    fn launch(&self, _: &str) -> io::Result<Link> {
        link_to(|input, output| engine::serve(input, output))
    }
}

/// A link whose far end runs `far` in place of a script's process.
pub(crate) fn link_to(far: impl FnOnce(io::PipeReader, io::PipeWriter) + Send + 'static) -> io::Result<Link> {
    let (their_input, our_output) = io::pipe()?;
    let (our_input, their_output) = io::pipe()?;
    std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(move || far(their_input, their_output))?;
    Link::over(our_input, our_output, Box::new(()))
}

/// A process under an attacker's control. It loads like a script with these functions, then
/// answers every call with `answer`, whatever it was asked.
pub(crate) struct Liar {
    pub functions: Vec<String>,
    pub answer: String,
}

impl Launcher for Liar {
    fn launch(&self, _: &str) -> io::Result<Link> {
        let loaded = serde_json::to_string(&FromScript::Loaded { functions: self.functions.clone() }).unwrap();
        let answer = self.answer.clone();
        link_to(move |input, mut output| {
            let mut lines = BufReader::new(input).lines();
            let mut next = loaded;
            while lines.next().is_some_and(|line| line.is_ok()) {
                if output.write_all(next.as_bytes()).and_then(|()| output.write_all(b"\n")).is_err() {
                    return;
                }
                next = answer.clone();
            }
        })
    }
}

fn ask(messages: &[ToScript]) -> Vec<FromScript> {
    let mut input = Vec::new();
    for message in messages {
        input.extend(serde_json::to_vec(message).unwrap());
        input.push(b'\n');
    }
    // The size the real process gives its thread. A debug build needs it.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let mut output = Vec::new();
            engine::serve(input.as_slice(), &mut output);
            output.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| serde_json::from_slice(l).unwrap()).collect()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Runs `body` as an event handler and returns what it asked for, and its error.
fn run(body: &str) -> (Vec<Action>, Fields, Option<String>) {
    let mut event = Fields::new();
    event.insert("network".into(), "net".into());
    event.insert("target".into(), "#a".into());
    let answers = ask(&[
        ToScript::Load { source: format!("function f(n) {{ f(n + 1); }}\nfunction on_text(e) {{ {body} }}") },
        ToScript::Call { function: "on_text".into(), event, vars: Fields::new() },
    ]);
    match answers.into_iter().last() {
        Some(FromScript::Done { actions, vars, error }) => (actions, vars, error),
        Some(FromScript::Refused { error }) => (Vec::new(), Fields::new(), Some(error)),
        other => panic!("unexpected answer {other:?}"),
    }
}

#[test]
fn a_script_cannot_escape_hang_or_grow() {
    let nested = |open: &str, close: &str| format!("let x = {}1{};", open.repeat(20_000), close.repeat(20_000));
    let hostile = [
        // Ways to turn text into code.
        (r#"eval("1")"#.to_owned(), "eval is not defined"),
        (r#"(0, globalThis.eval)("1")"#.to_owned(), "not a function"),
        (r#"new Function("return 1")()"#.to_owned(), "Function is not defined"),
        (r#"(function () {}).constructor("return 1")()"#.to_owned(), "not a function"),
        (r#"(function* () {}).constructor("yield 1")()"#.to_owned(), "not a function"),
        (r#"(async function () {}).constructor("return 1")()"#.to_owned(), "not a function"),
        (r#"(async function* () {}).constructor("yield 1")()"#.to_owned(), "not a function"),
        (r#"(class {}).constructor("return 1")()"#.to_owned(), "not a function"),
        (r#"say.constructor("return 1")()"#.to_owned(), "not a function"),
        // Ways out.
        (r#"return import("fs")"#.to_owned(), "could not load module"),
        (r#"require("fs")"#.to_owned(), "require is not defined"),
        (r#"fetch("https://example.com")"#.to_owned(), "fetch is not defined"),
        ("process.exit()".to_owned(), "process is not defined"),
        ("new Uint8Array(1)".to_owned(), "Uint8Array is not defined"),
        ("Atomics.wait()".to_owned(), "Atomics is not defined"),
        ("new Proxy({}, {})".to_owned(), "Proxy is not defined"),
        // Ways to hang.
        ("for (;;) {}".to_owned(), "more than a second"),
        ("for (;;) { try { for (;;) {} } catch {} }".to_owned(), "more than a second"),
        (r#"/^(a+)+$/.test("a".repeat(40) + "b")"#.to_owned(), "more than a second"),
        ("const again = () => Promise.resolve().then(again); return again();".to_owned(), ""),
        ("return new Promise(() => {})".to_owned(), ""),
        ("echo({ toString() { for (;;) {} } })".to_owned(), "more than a second"),
        // Ways to grow.
        ("f(0);".to_owned(), "Maximum call stack"),
        (r#"let s = "aaaaaaaa"; for (;;) s += s;"#.to_owned(), "string too long"),
        (r#"const a = []; for (;;) a.push("x".repeat(1000) + a.length);"#.to_owned(), "out of memory"),
        ("new Array(1e9).fill(1)".to_owned(), ""),
        (r#""x".padStart(2e9)"#.to_owned(), ""),
        (nested("(", ")"), "Maximum call stack"),
        (nested("[", "]"), "Maximum call stack"),
        (r#"for (;;) echo("x");"#.to_owned(), "at most 20"),
        // Bad values for Omairc's own calls.
        (r##"say("net", "#a", "hi\r\nQUIT")"##.to_owned(), "line break"),
        (r#"reply("\x01VERSION\x01")"#.to_owned(), "control character"),
        (r#"set_var("x", {})"#.to_owned(), "a variable holds text"),
        (r#"set_var("x", NaN)"#.to_owned(), "a variable holds text"),
        (r#"set_var("x", "\ud800")"#.to_owned(), "a variable holds text"),
        (r#"timer("t", 1.5, "f")"#.to_owned(), "whole seconds"),
        (r#"timer("t", Infinity, "f")"#.to_owned(), "whole seconds"),
        (r##"kick("net", "#a", "bob,al")"##.to_owned(), "not a nick"),
        (r##"kick("net", "#a", "bob", "bye\r\nQUIT")"##.to_owned(), "line break"),
        (r##"mode("net", "#a", "o", "bob")"##.to_owned(), "a mode is"),
        (r##"mode("net", "#a", "+o", "bob\r\nQUIT")"##.to_owned(), "a mode is"),
        (r##"mode("net", "#a", "+k", ":a b")"##.to_owned(), "a mode is"),
        (r##"ban("net", "#a", "")"##.to_owned(), "a mode is"),
        (r##"topic("net", "#a", "a\nb")"##.to_owned(), "line break"),
        (r#"web_get("https://a.b/" + "x".repeat(3000), "f")"#.to_owned(), "too long"),
        (r#"ask("", "f")"#.to_owned(), "empty"),
        (r#"for (let i = 0; i < 99; i += 1) set_var("v" + i, "\x01".repeat(1000));"#.to_owned(), "64 KB"),
        ("random(2, 1)".to_owned(), "random needs"),
        ("random(-1e300, 1e300)".to_owned(), "random needs"),
        ("random(NaN, 1)".to_owned(), "random needs"),
    ];
    for (body, expected) in hostile {
        let started = Instant::now();
        let (_, _, error) = run(&body);
        let shown: String = body.chars().take(60).collect();
        let error = error.unwrap_or_else(|| panic!("{shown} was not stopped"));
        assert!(error.contains(expected), "{shown} gave: {error}");
        assert!(started.elapsed() < Duration::from_secs(2), "{shown} took {:?}", started.elapsed());
    }
}

#[test]
fn a_script_gets_the_documented_calls() {
    let (actions, vars, error) = run(
        r##"
        reply("one"); say("net", "#b", "/quit"); act("net", "#b", "waves"); notice("net", "bob", "psst");
        echo("shown"); print("also shown"); timer("t", 5, "tick"); stop_timer("t");
        set_var("n", get_var("n", 41) + 1); set_var("s", "text"); set_var("b", true);
        kick("net", "#a", "bob"); kick("net", "#a", "bob", "bye now"); ban("net", "#a", "bob");
        mode("net", "#a", "+ov-b", "al", "bo", "x!*@*"); topic("net", "#a", "new topic");
        join("net", "#c"); part("net", "#c"); members("net", "#a", "got");
        web_get("https://a.b/c", "got"); ask("Name?", "got"); confirm("Sure?", "got");
        if (random(3, 3) !== 3) throw "bad roll";
        if (short(" a\n b\x02 ") !== "a b") throw "bad line";
        if (short("\u{1f600}".repeat(200)).length !== 2 * 99 + 1) throw "bad cut";
        set_var("gone", 1); set_var("gone", null);
        if (get_var("gone", "none") !== "none") throw "still there";
        if (get_var("missing") !== undefined) throw "bad default";
        echo(7);
        "##,
    );
    assert_eq!(error, None);
    let at = |target: &str, deed| Action::At { network: "net".into(), target: target.into(), deed };
    let send = |kind, target: &str, text: &str| at(target, Deed::Send { kind, text: text.into() });
    let kick = |reason: &str| at("#a", Deed::Kick { nick: "bob".into(), reason: reason.into() });
    let mode = |modes: &str, params: &[&str]| {
        at("#a", Deed::Mode { modes: modes.into(), params: params.iter().map(|param| (*param).into()).collect() })
    };
    let ask = |kind, text: &str| Action::Ask { kind, text: text.into(), function: "got".into() };
    assert_eq!(
        actions,
        [
            send(SendKind::Say, "#a", "one"),
            send(SendKind::Say, "#b", "/quit"),
            send(SendKind::Act, "#b", "waves"),
            send(SendKind::Notice, "bob", "psst"),
            Action::Echo { text: "shown".into() },
            Action::Echo { text: "also shown".into() },
            Action::Timer { name: "t".into(), seconds: 5, function: "tick".into() },
            Action::StopTimer { name: "t".into() },
            kick(""),
            kick("bye now"),
            mode("+b", &["bob!*@*"]),
            mode("+ov-b", &["al", "bo", "x!*@*"]),
            at("#a", Deed::Topic { text: "new topic".into() }),
            at("#c", Deed::Join),
            at("#c", Deed::Part),
            at("#a", Deed::Members { function: "got".into() }),
            Action::WebGet { url: "https://a.b/c".into(), function: "got".into() },
            ask(AskKind::Text, "Name?"),
            ask(AskKind::Confirm, "Sure?"),
            Action::Echo { text: "7".into() },
        ]
    );
    assert_eq!(serde_json::Value::Object(vars), serde_json::json!({ "n": 42, "s": "text", "b": true }));
}

fn done(answer: &FromScript) -> (&[Action], Option<&str>) {
    match answer {
        FromScript::Done { actions, error, .. } => (actions, error.as_deref()),
        other => panic!("unexpected answer {other:?}"),
    }
}

fn call(function: &str) -> ToScript {
    ToScript::Call { function: function.into(), event: Fields::new(), vars: Fields::new() }
}

#[test]
fn what_a_script_does_while_loading_reaches_nobody() {
    let source = "echo(\"top\");\nlet seen = 0;\nfunction on_text(e) { seen += 1; echo(\"seen \" + seen); }";
    let answers = ask(&[ToScript::Load { source: source.into() }, call("on_text"), call("on_text")]);
    let echo = |text: &str| vec![Action::Echo { text: text.into() }];
    assert_eq!(done(&answers[1]), (&echo("seen 1")[..], None));
    assert_eq!(done(&answers[2]), (&echo("seen 2")[..], None), "a script's own variables last between calls");
}

#[test]
fn a_script_that_cannot_run_says_why() {
    for (source, expected) in [
        ("function on_text(e) {\n  echo(\"x\"\n}", "(line 3)"),
        ("const on_text = (e) => echo(\"x\");", "nothing to run"),
        ("for (;;) {}", "more than a second"),
        ("import fs from \"fs\"; function on_text(e) {}", "Unexpected identifier"),
    ] {
        let answers = ask(&[ToScript::Load { source: source.into() }]);
        let [FromScript::Refused { error }] = &answers[..] else { panic!("{source} gave {answers:?}") };
        assert!(error.contains(expected), "{source} gave: {error}");
    }
    let source = "function on_text(e) {\n  nope();\n}\nasync function on_join(e) {\n  await null;\n  nope();\n}\nasync function on_part(e) { await null; echo(\"ok\"); }";
    let answers = ask(&[ToScript::Load { source: source.into() }, call("on_text"), call("on_join"), call("on_part")]);
    assert_eq!(done(&answers[1]).1, Some("nope is not defined (line 2)"));
    assert_eq!(done(&answers[2]).1, Some("nope is not defined (line 6)"));
    assert_eq!(done(&answers[3]), (&[Action::Echo { text: "ok".into() }][..], None));
}

/// Parts of JavaScript are left out, which QuickJS's own tests do not cover. This calls every
/// function a script can reach with odd arguments, each in a fresh interpreter. A crash ends the
/// whole test run, and so does an object QuickJS leaks, which it checks for as it closes.
#[test]
fn every_builtin_survives_odd_arguments() {
    const PROBE: &str = r#"
        const odd = [undefined, null, -1, 1e9, "x", "(", [], [1, , 3], {}, 10n, Symbol("s"), () => 1, new Date(NaN), /a/g, new Map(), Promise.resolve()];
        const seen = new Set(), found = [];
        const walk = (value) => {
            if (value === null || (typeof value !== "object" && typeof value !== "function") || seen.has(value)) return;
            seen.add(value);
            if (typeof value === "function") found.push(value);
            walk(Object.getPrototypeOf(value));
            for (const key of Reflect.ownKeys(value)) {
                const slot = Object.getOwnPropertyDescriptor(value, key);
                for (const part of [slot.value, slot.get, slot.set]) walk(part);
            }
        };
        odd.forEach(walk);
        [function* () {}(), async function* () {}(), [].values(), new Map().keys(), new Set().values(), "".matchAll(/a/g)].forEach(walk);
        walk(globalThis);
        function on_count(e) { set_var("count", found.length); }
        function on_try(e) {
            const f = found[e.index];
            for (let n = 0; n < 16; n += 1) {
                try { f.apply(odd[n], []); } catch {}
                try { f.apply(odd[n], [odd[n], odd[(n * 7 + 3) % 16]]); } catch {}
            }
            try { new f(odd[e.index % 16]); } catch {}
        }
    "#;
    let load = || ToScript::Load { source: PROBE.into() };
    let answers = ask(&[load(), call("on_count")]);
    let Some(FromScript::Done { vars, .. }) = answers.last() else { panic!("{answers:?}") };
    let count = vars["count"].as_u64().unwrap();
    assert!(count > 400, "only found {count}");
    let next = std::sync::atomic::AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if index >= count {
                    break;
                }
                let mut event = Fields::new();
                event.insert("index".into(), index.into());
                let answers = ask(&[load(), ToScript::Call { function: "on_try".into(), event, vars: Fields::new() }]);
                assert!(matches!(answers.last(), Some(FromScript::Done { .. })), "{index}: {answers:?}");
            });
        }
    });
}

fn on(access: Access, network: &str, scope: Scope) -> Rule {
    Rule::On { access, network: network.into(), scope }
}

#[test]
fn the_header_reads_only_its_own_forms() {
    let rules = parse_header("// Greets.\n// @read My Net/#a\n// @send here\n// @read n/@direct\n\nfunction f(e) {}\n// @send n/*\n");
    assert_eq!(
        rules.unwrap(),
        [
            on(Access::Read, "My Net", Scope::Named("#a".into())),
            on(Access::Read, "n", Scope::Directs),
            Rule::Here(Access::Send),
        ],
        "a line after the first code asks for nothing"
    );
    let rules = parse_header("// @moderate n/#a\n// @moderate here\n// @join n/*\n// @read here\n// @menu\n// @ask\n// @web wttr.in\n");
    assert_eq!(
        rules.unwrap(),
        [
            on(Access::Moderate, "n", Scope::Named("#a".into())),
            on(Access::Join, "n", Scope::Channels),
            Rule::Here(Access::Read),
            Rule::Here(Access::Moderate),
            Rule::Menu,
            Rule::Ask,
            Rule::Web("wttr.in".into()),
        ]
    );
    for bad in ["@todo", "@read", "@read #a", "@join here", "@write n/#a", "@moderate n/@direct", "@join n/@direct", "@menu all", "@ask me",
        "@web", "@web localhost", "@web 1.2.3.4", "@web [::1]", "@web https://a.b", "@web a.b/c", "@web a.b:8443", "@web me@a.b", "@web A.b", "@web *.a.b", "@web a.b\u{200b}",
        "@send n/", "@send n/#a,#b", "@send n/@everyone", "@send n/#a\u{202e}b", "@read n\u{200b}/#a"] {
        assert!(parse_header(&format!("// {bad}")).is_err(), "{bad:?} must be refused");
    }
}

fn place(network: &str, target: &str, kind: PlaceKind) -> Place {
    Place { network_id: network.into(), target: target.into(), kind, mapping: IrcCaseMapping::default() }
}

#[test]
fn a_permission_covers_only_what_it_names() {
    use PlaceKind::{Channel, Direct, Network};
    let read_all = [on(Access::Read, "n", Scope::Channels)];
    let one = [on(Access::Send, "n", Scope::Named("#A".into()))];
    let directs = [on(Access::Read, "n", Scope::Directs)];
    let cases = [
        (&read_all[..], Access::Read, place("n", "#a", Channel), true),
        (&read_all[..], Access::Read, place("n", "", Network), true),
        (&read_all[..], Access::Read, place("n", "bob", Direct), false),
        (&read_all[..], Access::Read, place("m", "#a", Channel), false),
        (&read_all[..], Access::Send, place("n", "#a", Channel), false),
        (&one[..], Access::Send, place("n", "#a", Channel), true),
        (&one[..], Access::Send, place("n", "#ab", Channel), false),
        (&one[..], Access::Read, place("n", "#a", Channel), false),
        (&directs[..], Access::Read, place("n", "bob", Direct), true),
        (&directs[..], Access::Read, place("n", "#a", Channel), false),
        (&directs[..], Access::Read, place("n", "", Network), false),
        (&[][..], Access::Read, place("n", "#a", Channel), false),
    ];
    for (rules, access, place, expected) in cases {
        assert_eq!(allows(rules, access, &place, None), expected, "{rules:?} {access:?} {place:?}");
    }
    let here = place("n", "#a", Channel);
    assert!(allows(&[Rule::Here(Access::Send)], Access::Send, &here, Some(&here)));
    assert!(!allows(&[Rule::Here(Access::Send)], Access::Send, &here, None));
    assert!(!allows(&[Rule::Here(Access::Send)], Access::Send, &place("n", "#b", Channel), Some(&here)));
    assert!(!allows(&[Rule::Here(Access::Send)], Access::Read, &here, Some(&here)));
    // No permission stands in for another.
    let all = [Access::Read, Access::Send, Access::Moderate, Access::Join];
    for granted in all {
        for wanted in all {
            let named = [on(granted, "n", Scope::Channels), Rule::Menu, Rule::Ask, Rule::Web("a.b".into())];
            assert_eq!(allows(&named, wanted, &here, None), granted == wanted, "{granted:?} {wanted:?}");
        }
    }
}

/// A host over a real folder, with a clock the test moves.
struct Bench {
    dir: TempDir,
    host: ScriptHost,
    now: Instant,
    notices: Vec<String>,
}

impl Bench {
    fn new(launcher: impl Launcher + 'static) -> Self {
        let dir = TempDir::new("scripts");
        let host = ScriptHost::new(dir.path().to_owned(), None, Box::new(launcher), Box::new(MemoryBacking::default()));
        Self { dir, host, now: Instant::now(), notices: Vec::new() }
    }

    /// Saves a script and reads the folder again. The length differs on each save in a test,
    /// so the change shows even when the file time does not move.
    fn save(&mut self, source: &str) {
        write(self.dir.path(), source);
        self.now += Duration::from_secs(1);
        self.poll();
    }

    fn poll(&mut self) -> Vec<Request> {
        let requests = self.host.poll(self.now);
        self.notices.extend(self.host.take_notices());
        requests
    }

    /// Polls without moving the clock until a notice contains `text`.
    fn until(&mut self, text: &str) -> Vec<Request> {
        let started = Instant::now();
        let mut requests = Vec::new();
        while !self.notices.iter().any(|notice| notice.contains(text)) {
            assert!(started.elapsed() < Duration::from_secs(20), "no {text:?} in {:?}", self.notices);
            requests.extend(self.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        self.notices.clear();
        requests
    }

    fn requests(&mut self) -> Vec<Request> {
        let started = Instant::now();
        loop {
            let requests = self.poll();
            if !requests.is_empty() {
                return requests;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "nothing asked: {:?}", self.notices);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn allow(&mut self) -> Vec<String> {
        let mut lines = self.host.allow("s", |name| Some(format!("id-{name}")), self.now);
        lines.extend(self.host.allow("s", |name| Some(format!("id-{name}")), self.now));
        lines
    }

    fn text(&mut self) {
        self.host.event("on_text", &place("id-n", "#a", PlaceKind::Channel), &Fields::new());
    }

    /// The user types the script's `/go` in #a.
    fn go(&mut self) {
        let event = Fields::from_iter([("nick".to_owned(), "me".into())]);
        let origin = Origin::user(Some(place("id-n", "#a", PlaceKind::Channel)), event, self.now);
        assert!(self.host.command("go", origin));
    }

    fn started(launcher: impl Launcher + 'static, source: &str) -> Self {
        let mut bench = Self::new(launcher);
        bench.save(source);
        bench.allow();
        bench.until("s is running");
        bench
    }
}

fn write(dir: &Path, source: &str) {
    std::fs::write(dir.join("s.js"), source).unwrap();
}

fn echoes(requests: &[Request]) -> Vec<&str> {
    requests.iter().filter_map(|r| if let Action::Echo { text } = &r.action { Some(text.as_str()) } else { None }).collect()
}

#[test]
fn a_script_runs_only_what_was_shown_and_allowed() {
    let mut bench = Bench::new(EngineThread);
    bench.save("// @read n/#a\nfunction on_text(e) { echo(\"v1\"); }");
    bench.until("needs your approval");
    bench.text();
    assert!(bench.poll().is_empty(), "nothing runs before approval");

    let shown = bench.host.allow("s", |name| Some(format!("id-{name}")), bench.now);
    assert!(shown.iter().any(|line| line.contains("read #a on n")), "{shown:?}");
    // The file asks for more between the two commands, so the second shows it again.
    bench.save("// @read n/#a\n// @send n/*\nfunction on_text(e) { echo(\"v2\"); }");
    let shown = bench.host.allow("s", |name| Some(format!("id-{name}")), bench.now);
    assert!(shown.iter().any(|line| line.contains("send to every channel on n")), "{shown:?}");
    assert!(bench.host.list()[0].contains("waiting"), "{:?}", bench.host.list());
    bench.host.allow("s", |name| Some(format!("id-{name}")), bench.now);
    bench.until("s is running");
    bench.text();
    assert_eq!(echoes(&bench.requests()), ["v2"]);
}

#[test]
fn an_edit_runs_at_once_and_keeps_variables() {
    let mut bench = Bench::new(EngineThread);
    bench.save("// @read n/#a\n// @send n/#a\nfunction on_text(e) { set_var(\"n\", 7); echo(\"old\"); }");
    bench.allow();
    bench.until("s is running");
    bench.text();
    assert_eq!(echoes(&bench.requests()), ["old"]);

    bench.save("// @read n/#a\nfunction on_text(e) { echo(\"broken\" }");
    bench.until("the version from before still runs");
    bench.text();
    assert_eq!(echoes(&bench.requests()), ["old"]);

    bench.save("// @read n/#a\nfunction on_text(e) { echo(\"new \" + get_var(\"n\", 0)); }");
    bench.until("s is running");
    bench.text();
    assert_eq!(echoes(&bench.requests()), ["new 7"]);
    let send = place("id-n", "#a", PlaceKind::Channel);
    assert!(!bench.host.authorize("s", Access::Send, &send, None, bench.now), "the edit gave up @send, so it is gone");

    bench.save("// @read n/#a\n// @read n/@direct\nfunction on_text(e) { echo(\"wider\"); }");
    bench.until("needs your approval");
    bench.text();
    assert!(bench.poll().is_empty(), "an edit that asks for more stops");

    std::fs::remove_file(bench.dir.path().join("s.js")).unwrap();
    bench.now += Duration::from_secs(1);
    bench.until("s was removed");
}

#[test]
fn approval_lasts_until_stop() {
    let dir = TempDir::new("scripts");
    let backing = MemoryBacking::default();
    write(dir.path(), "// @read n/#a\nfunction on_text(e) {}");
    let host = || ScriptHost::new(dir.path().to_owned(), None, Box::new(EngineThread), Box::new(backing.clone()));
    let now = Instant::now();
    let mut first = host();
    first.poll(now);
    first.allow("s", |_| Some("id".into()), now);
    first.allow("s", |_| Some("id".into()), now);
    let mut second = host();
    second.poll(now);
    assert!(!second.list()[0].contains("waiting"), "{:?}", second.list());
    second.revoke("s");
    let mut third = host();
    third.poll(now);
    assert!(third.list()[0].contains("waiting"), "{:?}", third.list());
}

#[test]
fn a_script_waits_for_a_slow_sandbox_and_then_starts() {
    struct Slow(Arc<Mutex<bool>>);
    impl Launcher for Slow {
        fn ready(&self, _: &str) -> bool {
            *self.0.lock().unwrap()
        }
        fn launch(&self, _: &str) -> io::Result<Link> {
            assert!(self.ready(""), "launched too early");
            EngineThread.launch("")
        }
    }
    let ready = Arc::new(Mutex::new(false));
    let mut bench = Bench::new(Slow(Arc::clone(&ready)));
    bench.save("function on_text(e) {}");
    bench.allow();
    bench.now += Duration::from_secs(300);
    bench.poll();
    assert!(bench.host.list()[0].contains("waiting for the system"), "{:?}", bench.host.list());
    *ready.lock().unwrap() = true;
    bench.until("s is running");
    bench.host.revoke("s");
    bench.poll();
    assert!(bench.host.list()[0].contains("allow it"), "{:?}", bench.host.list());
}

#[test]
fn sends_are_limited() {
    let mut bench = Bench::new(EngineThread);
    bench.save("// @send n/#a\nfunction on_text(e) {}");
    bench.allow();
    bench.until("s is running");
    let to = place("id-n", "#a", PlaceKind::Channel);
    let mut now = bench.now;
    let sent = (0..50).filter(|_| bench.host.authorize("s", Access::Send, &to, None, now)).count();
    assert_eq!(sent, 5);
    assert_eq!(bench.host.take_notices().len(), 1, "one notice, not one per line");
    now += Duration::from_secs(4);
    let sent = (0..50).filter(|_| bench.host.authorize("s", Access::Send, &to, None, now)).count();
    assert_eq!(sent, 2);
    assert!(!bench.host.authorize("s", Access::Send, &place("id-n", "#b", PlaceKind::Channel), None, now + Duration::from_secs(60)));
}

/// `EngineThread` with a web of one page.
struct Web(Arc<Mutex<Vec<String>>>);

impl Launcher for Web {
    fn launch(&self, script: &str) -> io::Result<Link> {
        EngineThread.launch(script)
    }

    fn web_get(&self, url: &str, host: &str) -> std::sync::mpsc::Receiver<WebReply> {
        assert_eq!(host, "wttr.in");
        self.0.lock().unwrap().push(url.to_owned());
        let (reply, waiting) = std::sync::mpsc::channel();
        reply.send(Ok((200, "sunny".to_owned()))).unwrap();
        waiting
    }
}

#[test]
fn a_web_reply_comes_back_to_the_command_that_asked() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut bench = Bench::started(
        Web(Arc::clone(&asked)),
        r#"// @web wttr.in
function cmd_go(e) { web_get("https://wttr.in/Lisbon", "got"); }
function got(e) { echo(`${e.nick} ${e.status} ${e.body}${e.error}`); }
function cmd_other(e) { web_get("https://example.com/", "got"); web_get("http://wttr.in/", "got"); }"#,
    );
    bench.go();
    let requests = bench.requests();
    assert_eq!(echoes(&requests), ["me 200 sunny"]);
    assert!(requests[0].origin.here().is_some(), "the answer still belongs to the command");
    assert!(bench.host.command("other", Origin::default()));
    bench.until("only the hosts in its");
    assert_eq!(*asked.lock().unwrap(), ["https://wttr.in/Lisbon"]);
    for _ in 0..20 {
        bench.go();
    }
    bench.until("asking the web too fast");
    assert!(asked.lock().unwrap().len() <= 6);
}

#[test]
fn a_question_needs_permission_and_a_user_who_just_acted() {
    let source = r#"// @read n/#a
// @ask
function on_text(e) { ask("From chat?", "got"); }
function cmd_go(e) { ask("Name?", "got"); confirm("Sure?", "got"); }
function got(e) { echo("got " + e.answer); timer("t", 1, "later"); }
function later(e) { confirm("From a timer?", "got"); }"#;
    let mut bench = Bench::started(EngineThread, source);
    bench.text();
    bench.until("only right after you use its command or menu");
    assert!(!bench.host.has_question());

    bench.go();
    bench.until("only one question can wait");
    let question = bench.host.take_question(bench.now).unwrap();
    assert_eq!((question.script.as_str(), question.text.as_str(), question.kind), ("s", "Name?", AskKind::Text));
    bench.host.answer(question, Some("Zoe".to_owned()), bench.now);
    assert_eq!(echoes(&bench.requests()), ["got Zoe"]);
    bench.now += Duration::from_secs(1);
    bench.until("only right after you use");
    assert!(!bench.host.has_question(), "a timer cannot ask");

    bench.go();
    while !bench.host.has_question() {
        bench.poll();
    }
    let question = bench.host.take_question(bench.now).unwrap();
    bench.host.answer(question, None, bench.now);
    assert_eq!(echoes(&bench.requests()), ["got null"]);

    bench.go();
    while !bench.host.has_question() {
        bench.poll();
    }
    assert!(bench.host.take_question(bench.now + Duration::from_secs(60)).is_none(), "an old question is dropped");

    let mut bench = Bench::started(EngineThread, "function cmd_go(e) { ask(\"Name?\", \"got\"); }");
    bench.go();
    bench.until("without // @ask");
    assert!(!bench.host.has_question());
}

/// `here` ends a minute after the user acted, however long a script passes it along.
#[test]
fn a_script_cannot_stretch_what_the_user_asked_for() {
    let mut bench = Bench::started(Web(Arc::default()), "// @web wttr.in\nfunction cmd_go(e) { web_get(\"https://wttr.in/\", \"again\"); }\nfunction again(e) { echo(\"x\"); web_get(\"https://wttr.in/\", \"again\"); }");
    bench.go();
    assert!(bench.requests()[0].origin.here().is_some());
    bench.now += Duration::from_secs(61);
    bench.requests();
    assert!(bench.requests()[0].origin.here().is_none());
}

#[test]
fn menu_entries_need_permission_and_take_their_label_from_the_name() {
    let functions = "function menu_nick_give_voice(e) { echo(\"voice \" + e.nick); }\nfunction menu_channel_tidy(e) {}\nfunction menu_other(e) {}\nfunction menu_nick_a\u{0435}(e) {}";
    let mut bench = Bench::started(EngineThread, &format!("// @menu\n{functions}"));
    let labels = |bench: &Bench, place| bench.host.menu(place).into_iter().map(|entry| entry.label).collect::<Vec<_>>();
    assert_eq!(labels(&bench, MenuPlace::Nick), ["Give voice"], "a name with other letters is no entry");
    assert_eq!(labels(&bench, MenuPlace::Channel), ["Tidy"]);
    let entry = bench.host.menu(MenuPlace::Nick).remove(0);
    let event = Fields::from_iter([("nick".to_owned(), "bob".into())]);
    bench.host.run_menu(&entry, Origin::user(None, event, bench.now));
    assert_eq!(echoes(&bench.requests()), ["voice bob"]);

    let bench = Bench::started(EngineThread, functions);
    assert!(bench.host.menu(MenuPlace::Nick).is_empty() && bench.host.menu(MenuPlace::Channel).is_empty());
}

#[test]
fn variables_last_until_the_script_is_stopped() {
    let (dir, saved) = (TempDir::new("scripts"), TempDir::new("script-vars"));
    let backing = MemoryBacking::default();
    let file = saved.path().join("s.json");
    let open = || Bench {
        dir: TempDir::new("unused"),
        host: ScriptHost::new(dir.path().to_owned(), Some(saved.path().to_owned()), Box::new(EngineThread), Box::new(backing.clone())),
        now: Instant::now(),
        notices: Vec::new(),
    };
    write(dir.path(), "function cmd_go(e) { set_var(\"n\", get_var(\"n\", 0) + 1); echo(\"n \" + get_var(\"n\")); }");
    let mut bench = open();
    bench.poll();
    bench.allow();
    bench.until("s is running");
    bench.go();
    assert_eq!(echoes(&bench.requests()), ["n 1"]);
    assert!(!file.exists(), "a change waits a moment");
    bench.now += Duration::from_secs(5);
    bench.poll();
    assert!(file.exists());
    bench.go();
    bench.requests();
    bench.host.save_vars();

    let mut bench = open();
    bench.until("s is running");
    bench.go();
    assert_eq!(echoes(&bench.requests()), ["n 3"], "they outlast the window");
    bench.host.revoke("s");
    assert!(!file.exists(), "stop forgets them");
    bench.host.save_vars();
    assert!(!file.exists());

    // A file that breaks the limits, or is not variables at all, counts as none.
    for bad in ["{\"n\": {}}", "not json", &format!("{{\"n\": \"{}\"}}", "x".repeat(2000))] {
        std::fs::write(&file, bad).unwrap();
        let mut bench = open();
        bench.poll();
        bench.allow();
        bench.until("s is running");
        bench.go();
        assert_eq!(echoes(&bench.requests()), ["n 1"], "{bad:.20}");
    }
}

#[test]
fn a_script_that_keeps_failing_stops() {
    let mut bench = Bench::new(EngineThread);
    bench.save("// @read n/#a\nfunction on_text(e) { for (;;) {} }");
    bench.allow();
    bench.until("s is running");
    for _ in 0..5 {
        bench.text();
    }
    bench.until("failed five times");
    assert!(bench.host.list()[0].contains("stopped"));
}

#[test]
fn a_timer_fires_once() {
    let mut bench = Bench::new(EngineThread);
    bench.save("// @read n/#a\nfunction on_text(e) { timer(\"t\", 30, \"tick\"); echo(\"set\"); }\nfunction tick(e) { echo(\"tick\"); }");
    bench.allow();
    bench.until("s is running");
    bench.text();
    assert_eq!(echoes(&bench.requests()), ["set"]);
    bench.now += Duration::from_secs(29);
    assert!(bench.poll().is_empty());
    bench.now += Duration::from_secs(1);
    assert_eq!(echoes(&bench.requests()), ["tick"]);
    bench.now += Duration::from_secs(60);
    assert!(bench.poll().is_empty());
}

#[test]
fn a_silent_process_is_ended_without_blocking_the_window() {
    let mut bench = Bench::new(Silent);
    bench.save("function on_text(e) {}");
    bench.allow();
    let started = Instant::now();
    bench.poll();
    assert!(started.elapsed() < Duration::from_secs(1), "a poll never waits");
    bench.now += Duration::from_secs(10);
    bench.until("took too long to load");
}

struct Silent;

impl Launcher for Silent {
    fn launch(&self, _: &str) -> io::Result<Link> {
        link_to(|mut input, _output| {
            let _ = io::copy(&mut input, &mut io::sink());
        })
    }
}

#[test]
fn a_process_that_breaks_the_protocol_is_ended() {
    let done = |actions: &str, vars: &str| format!(r#"{{"Done":{{"actions":[{actions}],"vars":{vars},"error":null}}}}"#);
    for (what, answer) in [
        ("not JSON", "hello".to_owned()),
        ("a second load", r#"{"Loaded":{"functions":["on_join"]}}"#.to_owned()),
        ("an endless line", "x".repeat(600 * 1024)),
    ] {
        let mut bench = Bench::new(Liar { functions: vec!["on_text".into()], answer });
        bench.save("// @read n/#a\n");
        bench.allow();
        bench.until("s is running");
        bench.text();
        assert!(bench.until("s stopped").is_empty(), "{what}");
    }

    // Well-formed, but over every limit the interpreter would have applied.
    let echo = r#"{"Echo":{"text":"x"}}"#;
    let at = |deed: &str| format!(r##"{{"At":{{"network":"n","target":"#a","deed":{deed}}}}}"##);
    let bad = [
        at(r#"{"Send":{"kind":"Say","text":"hi\r\nQUIT"}}"#),
        at(r#"{"Kick":{"nick":"bob\r\nQUIT","reason":""}}"#),
        at(r#"{"Mode":{"modes":"+o bob\r\nQUIT","params":[]}}"#),
        at(r#"{"Mode":{"modes":"+o","params":["bob\r\nQUIT"]}}"#),
        at(r#"{"Topic":{"text":"x\r\nQUIT"}}"#),
    ];
    let many = format!("{},{}", bad.join(","), vec![echo; 500].join(","));
    let mut bench = Bench::new(Liar { functions: vec!["on_text".into()], answer: done(&many, "{}") });
    bench.save("// @read n/#a\n");
    bench.allow();
    bench.until("s is running");
    bench.text();
    let requests = bench.requests();
    assert_eq!(requests.len(), 15, "20 at most, less the five with a line break");
    assert_eq!(echoes(&requests).len(), 15);
}

#[test]
fn a_flooding_process_fills_no_memory() {
    struct Flood(Arc<Mutex<usize>>);
    impl Launcher for Flood {
        fn launch(&self, _: &str) -> io::Result<Link> {
            let written = Arc::clone(&self.0);
            link_to(move |mut input, mut output| {
                let _ = input.read(&mut [0u8; 1]);
                let line = format!("{{\"Loaded\":{{\"functions\":[]}}}}{}\n", " ".repeat(4096));
                while output.write_all(line.as_bytes()).is_ok() {
                    *written.lock().unwrap() += line.len();
                }
            })
        }
    }
    let written = Arc::new(Mutex::new(0));
    let mut bench = Bench::new(Flood(Arc::clone(&written)));
    bench.save("function on_text(e) {}");
    bench.allow();
    std::thread::sleep(Duration::from_millis(300));
    assert!(*written.lock().unwrap() < 1024 * 1024, "the pipe holds the process back");
    bench.until("s stopped");
}

#[test]
fn the_example_scripts_load() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/scripts");
    let mut count = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|kind| kind != "js") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        parse_header(&source).unwrap();
        let answers = ask(&[ToScript::Load { source }]);
        assert!(matches!(answers[..], [FromScript::Loaded { .. }]), "{path:?}: {answers:?}");
        count += 1;
    }
    assert!(count > 0);
}

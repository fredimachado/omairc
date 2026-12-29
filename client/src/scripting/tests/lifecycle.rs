//! What outlives what: `here`, questions, menu entries and `on_connect` across time, edits and
//! stops, and the limits on how many scripts are read and run.

use super::*;

/// A gate the test opens. Closed, it holds back the sandbox, or the script's first answer.
#[derive(Clone, Default)]
struct Gate(Arc<Mutex<bool>>);

impl Gate {
    fn set(&self, open: bool) {
        *self.0.lock().unwrap() = open;
    }

    fn open(&self) -> bool {
        *self.0.lock().unwrap()
    }
}

struct Gated {
    sandbox: Gate,
    engine: Gate,
}

impl Launcher for Gated {
    fn ready(&self, _: &str) -> bool {
        self.sandbox.open()
    }

    fn launch(&self, _: &str) -> io::Result<Link> {
        let engine = self.engine.clone();
        link_to(move |input, output| {
            while !engine.open() {
                std::thread::sleep(Duration::from_millis(1));
            }
            engine::serve(input, output);
        })
    }
}

fn gated(sandbox: bool, engine: bool) -> (Bench, Gate, Gate) {
    let gates = (Gate::default(), Gate::default());
    gates.0.set(sandbox);
    gates.1.set(engine);
    (Bench::new(Gated { sandbox: gates.0.clone(), engine: gates.1.clone() }), gates.0, gates.1)
}

/// Polls until the host has a question.
fn asked(bench: &mut Bench) {
    let started = Instant::now();
    while !bench.host.has_question() {
        assert!(started.elapsed() < Duration::from_secs(20), "no question: {:?}", bench.notices);
        bench.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn here_ends_a_minute_after_the_user_acted() {
    let all = "// @read here\n// @send here\n// @moderate here\n";
    let accesses = [Access::Read, Access::Send, Access::Moderate];
    // A command that was slow to start, then one whose answer was slow to come.
    for (late, allowed) in [(59, true), (60, false), (61, false)] {
        let mut bench = Bench::started(EngineThread, &format!("{all}function cmd_go(e) {{ echo(\"x\"); }}"));
        bench.go();
        bench.now += Duration::from_secs(late);
        let request = bench.requests().remove(0);
        for access in accesses {
            assert_eq!(bench.may(access, &request), allowed, "{access:?} after {late} seconds");
        }
    }
    let mut bench = Bench::started(EngineThread, &format!("{all}function cmd_go(e) {{ echo(\"x\"); }}"));
    bench.go();
    let request = bench.requests().remove(0);
    assert!(bench.may(Access::Send, &request));
    bench.now += Duration::from_secs(60);
    assert!(!bench.may(Access::Send, &request), "the time of the check counts, not of the answer");

    // A callback that was queued in time and runs too late.
    let mut bench = Bench::started(EngineThread, &format!("{all}function cmd_go(e) {{ echo(\"first\"); }}\nfunction got(e) {{ echo(\"got\"); }}"));
    bench.go();
    let origin = bench.requests().remove(0).origin;
    bench.now += Duration::from_secs(59);
    bench.host.call_back("s", "got".to_owned(), origin, Fields::new());
    bench.now += Duration::from_secs(1);
    let request = bench.requests().remove(0);
    assert_eq!(echoes(std::slice::from_ref(&request)), ["got"]);
    assert!(accesses.iter().all(|access| !bench.may(*access, &request)));

    // A permission by name has no end.
    let mut bench = Bench::started(EngineThread, "// @send here\n// @send n/#a\nfunction cmd_go(e) { echo(\"x\"); }");
    bench.go();
    bench.now += Duration::from_secs(600);
    let request = bench.requests().remove(0);
    assert!(bench.may(Access::Send, &request));
}

const ASKS: &str = "// @ask\nfunction cmd_go(e) { ask(\"Color?\", \"got\"); }\nfunction got(e) { echo(\"old \" + e.answer); }\nfunction cmd_mark(e) { echo(\"mark\"); }";
const EDITED: &str = "function cmd_go(e) {}\nfunction got(e) { echo(\"new color \" + e.answer); }\nfunction cmd_mark(e) { echo(\"mark\"); }";

/// Runs `/mark` and gives everything the script did up to it.
fn mark(bench: &mut Bench) -> Vec<String> {
    let origin = Origin::user(None, Fields::new(), bench.now);
    assert!(bench.host.command("mark", origin));
    let started = Instant::now();
    let mut seen = Vec::new();
    while !seen.iter().any(|line| line == "mark") {
        assert!(started.elapsed() < Duration::from_secs(20), "{seen:?}");
        seen.extend(echoes(&bench.poll()).into_iter().map(str::to_owned));
        std::thread::sleep(Duration::from_millis(1));
    }
    seen
}

#[test]
fn an_answer_reaches_only_the_copy_that_asked() {
    // On screen while an edit takes over.
    let mut bench = Bench::started(EngineThread, ASKS);
    bench.go();
    asked(&mut bench);
    let question = bench.host.take_question(bench.now).unwrap();
    bench.save(EDITED);
    bench.until("s is running");
    bench.host.answer(question, Some("red".into()), bench.now);
    assert_eq!(mark(&mut bench), ["mark"]);
    assert!(bench.notices.iter().any(|notice| notice.contains("nothing was done")), "{:?}", bench.notices);

    // Still waiting while an edit takes over.
    let mut bench = Bench::started(EngineThread, ASKS);
    bench.go();
    asked(&mut bench);
    bench.save(EDITED);
    bench.until("s is running");
    assert!(!bench.host.has_question());
    assert!(bench.host.take_question(bench.now).is_none());

    // Stopped, and removed.
    for removed in [false, true] {
        let mut bench = Bench::started(EngineThread, ASKS);
        bench.go();
        asked(&mut bench);
        let question = bench.host.take_question(bench.now).unwrap();
        bench.go();
        asked(&mut bench);
        if removed {
            std::fs::remove_file(bench.dir.path().join("s.js")).unwrap();
            bench.now += Duration::from_secs(1);
            bench.until("s was removed");
        } else {
            bench.host.revoke("s");
        }
        assert!(!bench.host.has_question());
        bench.host.answer(question, Some("red".into()), bench.now);
        assert!(bench.poll().is_empty());
    }

    // An edit that fails to load leaves the copy that asked, and its question.
    let mut bench = Bench::started(EngineThread, ASKS);
    bench.go();
    asked(&mut bench);
    let question = bench.host.take_question(bench.now).unwrap();
    bench.go();
    asked(&mut bench);
    bench.save(&format!("{ASKS}\nfunction broken( {{"));
    bench.until("the version from before still runs");
    assert!(bench.host.has_question());
    bench.host.answer(question, Some("red".into()), bench.now);
    assert_eq!(mark(&mut bench), ["old red", "mark"]);
    let question = bench.host.take_question(bench.now).unwrap();
    bench.host.answer(question, None, bench.now);
    assert_eq!(mark(&mut bench), ["old null", "mark"]);
}

/// A question nobody can answer any more leaves room for the next one.
#[test]
fn an_old_question_does_not_block_other_scripts() {
    let mut bench = Bench::new(EngineThread);
    std::fs::write(bench.dir.path().join("t.js"), ASKS.replace("cmd_go", "cmd_other").replace("cmd_mark", "cmd_x")).unwrap();
    bench.save(ASKS);
    for name in ["s", "t"] {
        for _ in 0..2 {
            bench.host.allow(name, |_| None, bench.now);
        }
        bench.until(&format!("{name} is running"));
    }
    let other = |bench: &mut Bench| {
        assert!(bench.host.command("other", Origin::user(None, Fields::new(), bench.now)));
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(20) {
            bench.poll();
            if bench.host.take_question(bench.now).is_some_and(|question| question.script == "t") {
                return;
            }
        }
        panic!("t could not ask: {:?}", bench.notices);
    };
    bench.go();
    asked(&mut bench);
    bench.host.revoke("s");
    other(&mut bench);

    // One the window never had time to show.
    for _ in 0..2 {
        bench.host.allow("s", |_| None, bench.now);
    }
    bench.until("s is running");
    bench.go();
    asked(&mut bench);
    bench.now += Duration::from_secs(60);
    assert!(bench.host.command("other", Origin::user(None, Fields::new(), bench.now)));
    let started = Instant::now();
    let mut waiting = None;
    while waiting.is_none() && started.elapsed() < Duration::from_secs(5) {
        bench.poll();
        std::thread::sleep(Duration::from_millis(20));
        waiting = bench.host.take_question(bench.now);
    }
    assert_eq!(waiting.map(|question| question.script).as_deref(), Some("t"));
}

#[test]
fn a_menu_pick_reaches_only_the_copy_that_added_it() {
    let source = "// @menu\nfunction menu_nick_x(e) { echo(\"picked\"); }\nfunction cmd_mark(e) { echo(\"mark\"); }";
    let mut bench = Bench::started(EngineThread, source);
    let entry = bench.host.menu(MenuPlace::Nick).remove(0);
    let pick = |bench: &mut Bench, entry| bench.host.run_menu(entry, Origin::user(None, Fields::new(), bench.now));
    pick(&mut bench, &entry);
    assert_eq!(mark(&mut bench), ["picked", "mark"]);
    bench.save(&source.replace("// @menu\n", ""));
    bench.until("s is running");
    pick(&mut bench, &entry);
    assert_eq!(mark(&mut bench), ["mark"], "the edit gave up @menu");
    assert!(bench.notices.iter().any(|notice| notice.contains("nothing was done")));
}

const GREETS: &str = "// @read n/*\nfunction on_connect(e) { echo(\"up \" + e.n); }\nfunction cmd_mark(e) { echo(\"mark\"); }";

fn connect(bench: &mut Bench, number: i64) {
    let event = Fields::from_iter([("n".to_owned(), number.into())]);
    bench.host.connected(&place("id-n", "", PlaceKind::Network), &event);
}

#[test]
fn a_connect_reaches_a_script_that_is_still_starting() {
    // The sandbox is not ready, and then the script has not loaded.
    for (sandbox, engine) in [(false, true), (true, false), (false, false)] {
        let (mut bench, first, second) = gated(sandbox, engine);
        bench.save(GREETS);
        bench.allow();
        bench.poll();
        connect(&mut bench, 1);
        assert!(bench.poll().is_empty());
        first.set(true);
        bench.poll();
        second.set(true);
        bench.until("s is running");
        assert_eq!(mark(&mut bench), ["up 1", "mark"]);
        assert_eq!(mark(&mut bench), ["mark"], "once");
        connect(&mut bench, 2);
        assert_eq!(mark(&mut bench), ["up 2", "mark"], "and on the next connection as ever");
    }
}

#[test]
fn a_connect_is_never_stale_or_doubled() {
    let (mut bench, _, engine) = gated(true, false);
    bench.save(GREETS);
    bench.allow();
    bench.poll();
    // Gone before the script was ready.
    connect(&mut bench, 1);
    bench.host.forget_connects(|_| false);
    engine.set(true);
    bench.until("s is running");
    assert_eq!(mark(&mut bench), ["mark"]);

    // Gone and back: only the connection that lasts counts.
    engine.set(false);
    bench.save(&format!("{GREETS}\n// 2"));
    connect(&mut bench, 2);
    connect(&mut bench, 3);
    bench.host.forget_connects(|id| id == "id-n");
    assert_eq!(mark(&mut bench), ["mark"], "the copy that is about to go leaves it");
    engine.set(true);
    bench.until("s is running");
    assert_eq!(mark(&mut bench), ["up 3", "mark"]);

    // The edit does not load, so the old copy gets it after all.
    engine.set(false);
    bench.save(&format!("{GREETS}\nfunction broken( {{"));
    connect(&mut bench, 4);
    engine.set(true);
    bench.until("the version from before still runs");
    assert_eq!(mark(&mut bench), ["up 4", "mark"]);

    // A reload does not repeat it, and neither does a new approval.
    bench.save(GREETS);
    bench.until("s is running");
    bench.host.reload("s", bench.now);
    bench.until("s is running");
    assert_eq!(mark(&mut bench), ["mark"], "not on a reload");
    bench.host.revoke("s");
    connect(&mut bench, 5);
    bench.allow();
    bench.until("s is running");
    assert_eq!(mark(&mut bench), ["mark"], "not for a script allowed later");
}

#[test]
fn a_connect_needs_the_permission_to_read_the_network() {
    for header in ["", "// @read n/#a\n", "// @read other/*\n", "// @send n/*\n"] {
        let (mut bench, _, engine) = gated(true, false);
        bench.save(&GREETS.replace("// @read n/*\n", header));
        bench.allow();
        bench.poll();
        connect(&mut bench, 1);
        engine.set(true);
        bench.until("s is running");
        assert_eq!(mark(&mut bench), ["mark"], "{header:?}");
    }
}

#[test]
fn a_list_starts_with_the_danger_even_with_no_scripts() {
    let backing = MemoryBacking::default();
    let dir = TempDir::new("scripts");
    let open = || ScriptHost::new(dir.path().to_owned(), None, Box::new(EngineThread), Box::new(backing.clone()));
    let empty = |list: &[String]| list.len() == 1 && list[0].starts_with("No scripts. Put a .js file in ");
    let danger = |list: &[String]| list.len() == 2 && list[0].starts_with("DANGER") && list[0].contains("off ends it") && empty(&list[1..]);
    let mut now = Instant::now();
    let mut host = open();
    host.poll(now);
    assert!(empty(&host.list()), "{:?}", host.list());
    host.allow_all(now);
    host.allow_all(now);
    assert!(danger(&host.list()), "{:?}", host.list());

    write(dir.path(), "function f() {}");
    now += Duration::from_secs(1);
    host.poll(now);
    assert!(host.list()[0].starts_with("DANGER") && host.list()[1].starts_with("s:"), "{:?}", host.list());
    std::fs::remove_file(dir.path().join("s.js")).unwrap();
    now += Duration::from_secs(1);
    host.poll(now);
    assert!(danger(&host.list()), "{:?}", host.list());

    let mut host = open();
    host.poll(now);
    assert!(danger(&host.list()), "after a restart: {:?}", host.list());
    host.stop_allowing_all(now);
    assert!(empty(&host.list()), "{:?}", host.list());
}

#[test]
fn the_whole_folder_of_examples_can_be_used() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/scripts");
    let names: Vec<String> = std::fs::read_dir(&examples)
        .unwrap()
        .filter_map(|entry| Some(entry.unwrap().file_name().to_str()?.strip_suffix(".js")?.to_owned()))
        .collect();
    assert!(names.len() > 16, "{names:?}");
    let now = Instant::now();
    let mut host = ScriptHost::new(examples, None, Box::new(EngineThread), Box::new(MemoryBacking::default()));
    host.poll(now);
    let list = host.list();
    for name in &names {
        assert!(list.iter().any(|line| line.starts_with(&format!("{name}: "))), "{name} is missing");
    }
    assert!(host.allow("youtube", |_| Some("id".into()), now)[0].contains("asks to"));
    assert_eq!(host.allow("youtube", |_| Some("id".into()), now), ["youtube is allowed"]);
    assert!(host.list().contains(&"youtube: starting".to_owned()));
}

#[test]
fn only_so_many_scripts_run_at_once() {
    let mut bench = Bench::new(EngineThread);
    for number in 0..18 {
        std::fs::write(bench.dir.path().join(format!("n{number:02}.js")), "function on_text(e) {}").unwrap();
    }
    bench.poll();
    bench.host.allow_all(bench.now);
    bench.host.allow_all(bench.now);
    let states = |bench: &Bench, state: &str| {
        bench.host.list().iter().filter(|line| line.contains(&format!(": {state}"))).map(|line| line[..3].to_owned()).collect::<Vec<_>>()
    };
    let settle = |bench: &mut Bench| {
        let started = Instant::now();
        while states(bench, "running").len() < 16 || !states(bench, "starting").is_empty() {
            assert!(started.elapsed() < Duration::from_secs(20), "{:?}", bench.host.list());
            bench.poll();
            assert!(states(bench, "running").len() + states(bench, "starting").len() <= 16);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    settle(&mut bench);
    assert_eq!(states(&bench, "waiting, because 16 scripts run already"), ["n16", "n17"]);
    let told = |bench: &Bench| bench.notices.iter().filter(|notice| notice.contains("because 16 scripts run already")).count();
    for _ in 0..20 {
        bench.poll();
    }
    assert_eq!(told(&bench), 2, "each says so once: {:?}", bench.notices);

    // A copy that replaces one that runs needs no room of its own.
    bench.host.reload("n03", bench.now);
    settle(&mut bench);
    assert_eq!(states(&bench, "waiting"), ["n16", "n17"]);

    bench.host.revoke("n03");
    settle(&mut bench);
    assert_eq!(states(&bench, "waiting"), ["n17"]);
    std::fs::remove_file(bench.dir.path().join("n05.js")).unwrap();
    bench.now += Duration::from_secs(1);
    bench.poll();
    settle(&mut bench);
    assert!(states(&bench, "waiting").is_empty());
}

#[test]
fn a_folder_with_too_many_scripts_says_so() {
    let mut bench = Bench::new(EngineThread);
    for number in 0..202 {
        std::fs::write(bench.dir.path().join(format!("n{number:03}.js")), "").unwrap();
    }
    let line = "Omairc reads 200 scripts at most, so it left out 2 in the folder";
    bench.poll();
    bench.now += Duration::from_secs(1);
    bench.poll();
    assert_eq!(bench.notices.iter().filter(|notice| *notice == line).count(), 1);
    assert!(bench.host.list().iter().any(|shown| shown == line));
}

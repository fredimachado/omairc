//! What outlasts a run: a script's variables, and the user's approval of every script.

use super::*;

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
        // Still allowed, the next one would start by itself, and `allow` would start it twice.
        bench.host.revoke("s");
    }
}

#[test]
fn everything_is_the_users_to_give_and_to_take_back() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let backing = MemoryBacking::default();
    let dir = TempDir::new("scripts");
    let open = || Bench {
        dir: TempDir::new("unused"),
        host: ScriptHost::new(dir.path().to_owned(), None, Box::new(Web(Arc::clone(&asked))), Box::new(backing.clone())),
        now: Instant::now(),
        notices: Vec::new(),
    };
    let source = "// @read n/#b\nfunction on_text(e) { echo(\"heard\"); web_get(\"https://wttr.in/\", \"got\"); }\nfunction got(e) {}\nfunction menu_nick_x(e) {}\nfunction cmd_go(e) { confirm(\"Sure?\", \"got\"); }";
    write(dir.path(), source);
    let mut bench = open();
    bench.poll();
    let far = place("id-other", "bob", PlaceKind::Direct);
    let may = |bench: &mut Bench, access| bench.host.authorize("s", access, &far, &Origin::default(), bench.now);

    assert!(bench.host.allow_all(bench.now)[0].starts_with("DANGER"), "once is not enough");
    assert!(!bench.host.list()[0].contains("DANGER"));
    assert_eq!(bench.host.allow_all(bench.now), ["Every script is allowed everything"]);
    bench.until("s is running, allowed everything");
    for access in [Access::Read, Access::Send, Access::Moderate, Access::Join] {
        assert!(may(&mut bench, access), "{access:?}");
    }
    bench.text();
    assert_eq!(echoes(&bench.requests()), ["heard"], "its header asks only for #b");
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(bench.host.menu(MenuPlace::Nick).len(), 1);
    assert!(bench.host.list()[0].contains("DANGER"));
    bench.go();
    while !bench.host.has_question() {
        bench.poll();
    }

    // A new script starts without a word from the user, and so does everything after a restart.
    std::fs::write(dir.path().join("new.js"), "// @send n/*\nfunction cmd_new(e) {}").unwrap();
    bench.now += Duration::from_secs(1);
    bench.until("new is running, allowed everything");
    let mut bench = open();
    bench.until("s is running, allowed everything");
    assert!(bench.host.revoke("s").contains("until you save it"));
    assert!(!may(&mut bench, Access::Send));
    bench.host.reload("s", bench.now);
    bench.until("s is running, allowed everything");

    // Taking it back works at once. A script with an approval of its own keeps only that.
    assert_eq!(bench.host.stop_allowing_all(bench.now), ["Scripts need your approval again"]);
    assert!(!may(&mut bench, Access::Send) && bench.host.menu(MenuPlace::Nick).is_empty());
    bench.until("s needs your approval");
    bench.allow();
    bench.until("s is running");
    assert!(!may(&mut bench, Access::Send));
    assert!(!bench.host.list().iter().any(|line| line.contains("DANGER")));
    let mut bench = open();
    bench.until("new needs your approval");
    assert!(!bench.notices.iter().any(|notice| notice.contains("everything")));
}

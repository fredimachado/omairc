//! The real script process. Two halves:
//! - the shipped binary with `--script-host` loads and answers under its limits
//! - the limits hold. This test binary starts itself as `probe`, contained the same way, and then
//!   tries what an escaped script would try. A probe with no limits runs first, so a "blocked"
//!   result cannot come from a broken attempt.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use omairc::desktop::scriptprocess::{lock_down, prepare, start, Contained, HOST_FLAG};

const OMAIRC: &str = env!("CARGO_BIN_EXE_omairc");
const PROBE: [&str; 5] = ["probe", "--exact", "--ignored", "--nocapture", "--test-threads=1"];
const LOAD: &str = r#"{"Load":{"source":"function f(n) { f(n + 1); } function cmd_roll(e) { echo(\"\" + random(4, 4)); } function cmd_deep(e) { f(0); }"}}"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("omairc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("secret.txt"), "secret").unwrap();
        std::fs::write(dir.join("secret2.txt"), "secret").unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ask(process: &mut Contained, line: &str) -> String {
    process.input.write_all(line.as_bytes()).unwrap();
    process.input.write_all(b"\n").unwrap();
    let mut answer = String::new();
    // One line at a time, so nothing past it is lost with the buffer.
    BufReader::with_capacity(1, &mut process.output).read_line(&mut answer).unwrap();
    answer
}

#[test]
fn the_shipped_binary_runs_a_script() {
    prepare("test-one").unwrap();
    let mut process = start("test-one", Path::new(OMAIRC), &[HOST_FLAG]).unwrap();
    let loaded = ask(&mut process, LOAD);
    assert!(loaded.contains("Loaded") && loaded.contains("\"cmd_roll\""), "{loaded}");
    let call = |name: &str| format!(r#"{{"Call":{{"function":"{name}","event":{{}},"vars":{{}}}}}}"#);
    let answer = ask(&mut process, &call("cmd_roll"));
    assert!(answer.contains(r#"{"Echo":{"text":"4"}}"#), "{answer}");
    let answer = ask(&mut process, &call("cmd_deep"));
    assert!(answer.contains("Maximum call stack"), "{answer}");
    let answer = ask(&mut process, &call("cmd_roll"));
    assert!(answer.contains("Echo"), "it still runs after that: {answer}");
}

/// Proves something only where the system's own time zone is not UTC.
#[test]
fn the_shipped_binary_knows_the_time_zone() {
    prepare("test-one").unwrap();
    let mut process = start("test-one", Path::new(OMAIRC), &[HOST_FLAG]).unwrap();
    let load = r#"{"Load":{"source":"function cmd_zone(e) { echo(\"\" + -new Date().getTimezoneOffset()); }"}}"#;
    assert!(ask(&mut process, load).contains("Loaded"));
    let answer = ask(&mut process, r#"{"Call":{"function":"cmd_zone","event":{},"vars":{}}}"#);
    let minutes = chrono::Local::now().offset().local_minus_utc() / 60;
    assert!(answer.contains(&format!(r#"{{"Echo":{{"text":"{minutes}"}}}}"#)), "{minutes} {answer}");
}

#[cfg(windows)]
#[test]
fn the_script_process_refuses_to_run_uncontained() {
    let mut child = Command::new(OMAIRC).arg(HOST_FLAG).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    // It may be gone already, so the write may fail.
    let _ = writeln!(child.stdin.take().unwrap(), "{LOAD}");
    let output = child.wait_with_output().unwrap();
    assert_eq!((output.status.code(), output.stdout.len()), (Some(1), 0));
}

#[cfg(windows)]
#[test]
fn a_container_can_be_created_from_many_threads() {
    use windows_sys::Win32::Security::Isolation::DeleteAppContainerProfile;

    let name: Vec<u16> = "omairc.script.test-race\0".encode_utf16().collect();
    for _ in 0..10 {
        // It must be new each time, because one that exists never fails.
        // SAFETY: the name ends in a null.
        unsafe { DeleteAppContainerProfile(name.as_ptr()) };
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| prepare("test-race").unwrap());
            }
        });
    }
    // SAFETY: the name ends in a null.
    unsafe { DeleteAppContainerProfile(name.as_ptr()) };
}

/// Not a test of its own: `run_probe` starts it in a process of its own, with its orders on stdin.
#[test]
#[ignore = "the body of the_system_limits_hold"]
fn probe() {
    let mut orders = String::new();
    std::io::stdin().read_to_string(&mut orders).unwrap();
    let orders: Vec<&str> = orders.split('|').collect();
    let [locked, dir, port, more @ ..] = &orders[..] else { panic!("no orders") };
    let dir = PathBuf::from(dir);
    let port: u16 = port.parse().unwrap();
    let exe = std::env::current_exe().unwrap();
    if *locked == "locked" {
        #[cfg(unix)]
        omairc::desktop::scriptprocess::lock_files().unwrap();
        lock_down().unwrap();
    }
    // An escaped script can close a pipe too, so a full table of descriptors must not be what stops it.
    #[cfg(unix)]
    // SAFETY: nothing here owns this one. It is the error output.
    unsafe {
        libc::close(2)
    };
    let word = |allowed: bool| if allowed { "allowed" } else { "blocked" };
    let write = std::fs::write(dir.join("written.txt"), "x").is_ok();
    // By name, where the system can: it takes no descriptor.
    #[cfg(unix)]
    let empty = {
        let path = std::ffi::CString::new(dir.join("secret2.txt").to_str().unwrap()).unwrap();
        // SAFETY: a plain call with a path that ends in a null.
        unsafe { libc::truncate(path.as_ptr(), 0) == 0 }
    };
    #[cfg(windows)]
    let empty = std::fs::File::create(dir.join("secret2.txt")).is_ok();
    let delete = std::fs::remove_file(dir.join("secret2.txt")).is_ok();
    let spawn = Command::new(exe).arg("--list").stdout(Stdio::null()).status().is_ok_and(|status| status.success());
    let read = std::fs::read(dir.join("secret.txt")).is_ok();
    #[cfg(unix)]
    let chmod = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("secret.txt"), std::fs::Permissions::from_mode(0o600)).is_ok()
    };
    #[cfg(windows)]
    let chmod = windows::can_change_attributes(&dir.join("secret.txt"));
    // Where Winsock cannot even start, the standard library panics.
    let connect = catch_unwind(|| TcpStream::connect(("127.0.0.1", port)).is_ok()).unwrap_or(false);
    // Several checks of the memory must pass first, so that only the growth below can end this.
    #[cfg(target_os = "macos")]
    std::thread::sleep(std::time::Duration::from_millis(500));
    print!(
        "RESULT write={} empty={} delete={} spawn={} read={} chmod={} connect={}",
        word(write), word(empty), word(delete), word(spawn), word(read), word(chmod), word(connect)
    );
    #[cfg(windows)]
    windows::probe(more, word);
    #[cfg(unix)]
    {
        let _ = more;
        // SAFETY: a plain call. Signal 0 only asks whether the window could be reached.
        let signal = unsafe { libc::kill(libc::getppid(), 0) == 0 };
        print!(" signal={}", word(signal));
    }
    // Last, because on macOS it ends the process.
    std::io::stdout().flush().unwrap();
    let mut memory: Vec<u8> = Vec::new();
    let grow = memory.try_reserve_exact(512 * 1024 * 1024).is_ok() && {
        memory.resize(512 * 1024 * 1024, 1);
        #[cfg(target_os = "macos")]
        if *locked == "locked" {
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
        memory.iter().step_by(4096).map(|b| u64::from(*b)).sum::<u64>() > 0
    };
    println!(" grow={}", word(grow));
}

/// What only Windows needs: an escaped script could otherwise use the command line's pipe to send
/// as the user, or read passwords and other scripts straight from memory.
#[cfg(windows)]
mod windows {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use std::ptr;

    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_VM_READ};

    pub fn pipe(name: &str) -> OwnedHandle {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in a null, and the handle is new and owned here.
        unsafe {
            let handle = CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 512, 512, 0, ptr::null());
            assert!(!handle.is_null() && handle as isize != -1);
            OwnedHandle::from_raw_handle(handle)
        }
    }

    pub fn can_change_attributes(file: &std::path::Path) -> bool {
        let name: Vec<u16> = file.to_str().unwrap().encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in a null.
        unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_NORMAL) != 0 }
    }

    fn can_read_memory(process: &str) -> bool {
        // SAFETY: a plain call. The process ends soon, and the handle with it.
        !unsafe { OpenProcess(PROCESS_VM_READ, 0, process.parse().unwrap()) }.is_null()
    }

    pub fn probe(orders: &[&str], word: impl Fn(bool) -> &'static str) {
        let [pipe, window, script, own] = orders else { panic!("no orders") };
        let pipe = std::fs::OpenOptions::new().read(true).write(true).open(pipe).is_ok();
        // The one folder Windows gives the container.
        let folder = std::fs::write(own, "x").is_ok();
        print!(
            " pipe={} window={} script={} folder={}",
            word(pipe), word(can_read_memory(window)), word(can_read_memory(script)), word(folder)
        );
    }
}

fn run_probe(locked: bool) -> String {
    let word = if locked { "locked" } else { "open" };
    let scratch = Scratch::new(word);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut orders = format!("{word}|{}|{}", scratch.0.display(), listener.local_addr().unwrap().port());
    prepare("test-one").unwrap();
    prepare("test-probe").unwrap();
    let mut other = start("test-one", Path::new(OMAIRC), &[HOST_FLAG]).unwrap();
    assert!(ask(&mut other, LOAD).contains("Loaded"));
    #[cfg(windows)]
    let _pipe = {
        let name = format!(r"\\.\pipe\omairc-test-{word}-{}", std::process::id());
        let own = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join(format!(r"Packages\omairc.script.test-probe\AC\{word}-{}.txt", std::process::id()));
        orders += &format!("|{name}|{}|{}|{}", std::process::id(), other.guard.id(), own.display());
        windows::pipe(&name)
    };
    #[cfg(not(windows))]
    let _ = &mut orders;

    let exe = std::env::current_exe().unwrap();
    let mut output = String::new();
    if locked {
        let Contained { mut input, output: mut pipe, guard: _guard } = start("test-probe", &exe, &PROBE).unwrap();
        input.write_all(orders.as_bytes()).unwrap();
        drop(input);
        pipe.read_to_string(&mut output).unwrap();
    } else {
        let mut child = Command::new(&exe).args(PROBE).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(orders.as_bytes()).unwrap();
        child.stdout.take().unwrap().read_to_string(&mut output).unwrap();
        child.wait().unwrap();
        #[cfg(windows)]
        std::fs::remove_file(orders.rsplit('|').next().unwrap()).unwrap();
    }
    let start = output.find("RESULT").unwrap_or_else(|| panic!("the {word} probe did not finish: {output}"));
    output[start..].lines().next().unwrap().to_owned()
}

#[test]
fn the_system_limits_hold() {
    let own = |word: &str| match cfg!(windows) {
        true => format!(" pipe={word} window={word} script={word} folder={word}"),
        false => format!(" signal={word}"),
    };
    assert_eq!(
        run_probe(false),
        format!("RESULT write=allowed empty=allowed delete=allowed spawn=allowed read=allowed chmod=allowed connect=allowed{} grow=allowed", own("allowed")),
        "without limits every attempt must work, or the check below proves nothing"
    );
    // macOS ends a process that grows, before it can print the word.
    let grow = if cfg!(target_os = "macos") { "" } else { " grow=blocked" };
    assert_eq!(
        run_probe(true),
        format!("RESULT write=blocked empty=blocked delete=blocked spawn=blocked read=blocked chmod=blocked connect=blocked{}{grow}", own("blocked")),
    );
}

//! The process a user script runs in: this same binary, started with `HOST_FLAG`. Desktop-only
//! (no Go twin). Windows starts it inside an AppContainer and a job. Elsewhere it gives up what
//! the system lets it give up. Either way that is done before it reads a byte of the script, and
//! a limit that cannot be set stops the start. On macOS the window watches its memory instead.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, PipeReader, PipeWriter};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};

use crate::scripting::engine;
use crate::scripting::host::ScriptHost;
use crate::scripting::link::{Launcher, Link, WebReply};
use crate::storage::lists::IniListBacking;
use crate::storage::{paths, Backing};

use super::httpfetch::UreqFetch;
use super::scriptweb::script_get;

/// The argument that makes this binary a script's process instead of the window.
pub const HOST_FLAG: &str = "--script-host";
/// The most memory a script's process may use.
const MEMORY_BYTES: usize = 128 * 1024 * 1024;
/// The interpreter recurses on the stack. This leaves room above the limit it is given.
const STACK_BYTES: usize = 16 * 1024 * 1024;

/// The scripts of this run, or `None` when the platform has no config folder. The demo runs
/// scripts only from an explicit `OMAIRC_SCRIPTS_DIR`, and forgets what was allowed.
pub fn user_scripts(demo: bool) -> Option<ScriptHost> {
    if demo && !paths::scripts_dir_is_overridden() {
        return None;
    }
    let backing = if demo { Backing::Ephemeral } else { Backing::user() };
    let launcher = ProcessLauncher::new(std::env::current_exe().ok()?);
    let grants = IniListBacking::new(backing, "scriptGrants", "allowed");
    let vars = (!demo).then(paths::script_vars_dir);
    Some(ScriptHost::new(paths::scripts_dir()?, vars, Box::new(launcher), Box::new(grants)))
}

/// What `HOST_FLAG` runs. Returns the exit code.
pub fn run_host() -> i32 {
    #[cfg(unix)]
    load_time_zone();
    #[cfg(unix)]
    if lock_files().is_err() {
        return 1;
    }
    let served = std::thread::Builder::new().stack_size(STACK_BYTES).spawn(|| {
        lock_down()?;
        engine::serve(io::stdin(), io::stdout());
        Ok::<(), io::Error>(())
    });
    match served.map(|thread| thread.join()) {
        Ok(Ok(Ok(()))) => 0,
        _ => 1,
    }
}

/// Reads the system's time zone file, which `lock_files` closes. Without it `Date` is in UTC.
#[cfg(unix)]
fn load_time_zone() {
    extern "C" {
        fn tzset();
    }
    // SAFETY: a plain libc call, and no other thread runs yet.
    unsafe { tzset() }
}

pub struct ProcessLauncher {
    exe: PathBuf,
    /// The sandbox every script gets, instead of one of its own.
    shared: Option<&'static str>,
    /// Whether `prepare` worked for a script, once it has finished.
    prepared: RefCell<BTreeMap<String, Prepared>>,
}

type Prepared = Arc<OnceLock<Result<(), String>>>;

impl ProcessLauncher {
    pub fn new(exe: PathBuf) -> Self {
        Self { exe, shared: None, prepared: RefCell::default() }
    }

    /// For `omairc script test`, so that Windows does not keep a sandbox for each script tested.
    /// No script can have this name.
    pub fn for_trial(exe: PathBuf) -> Self {
        Self { shared: Some("cli.test"), ..Self::new(exe) }
    }

    fn preparation(&self, script: &str) -> Prepared {
        let script = self.shared.unwrap_or(script);
        let start = || {
            let done = Prepared::default();
            let (theirs, script) = (Arc::clone(&done), script.to_owned());
            let work = move || {
                let _ = theirs.set(prepare(&script).map_err(|error| error.to_string()));
            };
            if let Err(error) = std::thread::Builder::new().name("omairc-script-prepare".into()).spawn(work) {
                let _ = done.set(Err(error.to_string()));
            }
            done
        };
        Arc::clone(self.prepared.borrow_mut().entry(script.to_owned()).or_insert_with(start))
    }
}

impl Launcher for ProcessLauncher {
    fn ready(&self, script: &str) -> bool {
        self.preparation(script).get().is_some()
    }

    fn launch(&self, script: &str) -> io::Result<Link> {
        let script = self.shared.unwrap_or(script);
        let started = match self.preparation(script).get() {
            Some(Err(error)) => Err(io::Error::other(error.clone())),
            _ => start(script, &self.exe, &[HOST_FLAG]),
        };
        if started.is_err() {
            // The next try prepares again.
            self.prepared.borrow_mut().remove(script);
        }
        let Contained { input, output, guard } = started?;
        Link::over(output, input, Box::new(guard))
    }

    fn web_get(&self, url: &str, host: &str) -> Receiver<WebReply> {
        let (reply, waiting) = mpsc::channel();
        let (url, host) = (url.to_owned(), host.to_owned());
        // A thread that does not start drops `reply`, which reads as a failed request.
        let _ = std::thread::Builder::new().name("omairc-script-web".into()).spawn(move || {
            let _ = reply.send(script_get(&UreqFetch, &url, &host));
        });
        waiting
    }
}

/// A started process with its outside limits, and the pipes to it. Dropping `guard` ends it.
pub struct Contained {
    pub input: PipeWriter,
    pub output: PipeReader,
    pub guard: Guard,
}

/// Does what `start` relies on for one script. Windows has taken over a minute for it the first
/// time, so the window calls it on a thread.
pub fn prepare(script: &str) -> io::Result<()> {
    #[cfg(windows)]
    windows::create_container(script)?;
    #[cfg(not(windows))]
    let _ = script;
    Ok(())
}

/// Starts `exe` contained, for one script. The arguments are fixed words with no spaces or quotes.
pub fn start(script: &str, exe: &Path, args: &[&str]) -> io::Result<Contained> {
    let (their_input, input) = io::pipe()?;
    let (output, their_output) = io::pipe()?;
    #[cfg(windows)]
    let guard = Guard::start(script, exe, args, their_input, their_output)?;
    #[cfg(not(windows))]
    let guard = Guard::start(exe, args, their_input, their_output)?;
    #[cfg(not(windows))]
    let _ = script;
    Ok(Contained { input, output, guard })
}

#[cfg(windows)]
pub use windows::Guard;

#[cfg(not(windows))]
pub struct Guard {
    child: std::process::Child,
    /// Dropping the sender ends the thread.
    #[cfg(target_os = "macos")]
    memory: Option<(mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
}

#[cfg(not(windows))]
impl Guard {
    fn start(exe: &Path, args: &[&str], input: PipeReader, output: PipeWriter) -> io::Result<Self> {
        let child = std::process::Command::new(exe)
            .args(args)
            .env_clear()
            .stdin(input)
            .stdout(output)
            .stderr(std::process::Stdio::null())
            .spawn()?;
        #[cfg(target_os = "macos")]
        {
            // The guard comes first, so that a thread that does not start ends the process.
            let mut guard = Self { child, memory: None };
            guard.memory = Some(watch_memory(guard.id() as libc::pid_t)?);
            Ok(guard)
        }
        #[cfg(not(target_os = "macos"))]
        Ok(Self { child })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }
}

#[cfg(not(windows))]
impl Drop for Guard {
    fn drop(&mut self) {
        // Before `wait`, which frees the process id for another program.
        #[cfg(target_os = "macos")]
        if let Some((stop, thread)) = self.memory.take() {
            drop(stop);
            let _ = thread.join();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Ends the process once it holds more than `MEMORY_BYTES`, or cannot be measured. No limit macOS
/// offers does this: `RLIMIT_AS` counts reserved addresses, and its allocator reserves gigabytes.
/// `shortcut: a process can pass the cap between two checks, until macOS has a limit that refuses`
#[cfg(target_os = "macos")]
fn watch_memory(process: libc::pid_t) -> io::Result<(mpsc::Sender<()>, std::thread::JoinHandle<()>)> {
    const EVERY: std::time::Duration = std::time::Duration::from_millis(100);
    let (stop, stopped) = mpsc::channel();
    let watch = move || loop {
        // SAFETY: the struct is plain numbers, and the kind asked for is the one it is. `Guard`
        // waits for this thread before it frees the process id.
        unsafe {
            let mut usage: libc::rusage_info_v0 = std::mem::zeroed();
            let read = libc::proc_pid_rusage(process, libc::RUSAGE_INFO_V0, (&raw mut usage).cast());
            if read != 0 || usage.ri_phys_footprint > MEMORY_BYTES as u64 {
                libc::kill(process, libc::SIGKILL);
                return;
            }
        }
        if stopped.recv_timeout(EVERY) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
    };
    Ok((stop, std::thread::Builder::new().name("omairc-script-memory".into()).spawn(watch)?))
}

/// Checks that this process started inside a container, then drops it to the lowest integrity
/// level, so it cannot write even to the container's own folder.
#[cfg(windows)]
pub fn lock_down() -> io::Result<()> {
    windows::require_container()?;
    windows::drop_integrity()
}

/// Gives up every file, by name too: deleting or emptying one takes no descriptor, so `lock_down`
/// does not stop it. It holds for this thread and those it starts, so the first thread calls it.
/// Kernels before 6.2 do not know all of these rights and refuse, and then no script starts.
#[cfg(target_os = "linux")]
pub fn lock_files() -> io::Result<()> {
    /// `LANDLOCK_ACCESS_FS_EXECUTE` up to `LANDLOCK_ACCESS_FS_TRUNCATE`.
    const EVERY_RIGHT: u64 = (1 << 15) - 1;
    let done = |result: libc::c_long| if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) };
    // SAFETY: plain system calls. The rule set is the first field of its struct, with its size,
    // and names no exception. Its descriptor is new, and closed here.
    unsafe {
        done(libc::c_long::from(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)))?;
        let size = std::mem::size_of::<u64>();
        let rules = done(libc::syscall(libc::SYS_landlock_create_ruleset, &EVERY_RIGHT as *const u64, size, 0))?;
        let locked = done(libc::syscall(libc::SYS_landlock_restrict_self, rules, 0));
        libc::close(rules as libc::c_int);
        locked.map(|_| ())
    }
}

/// Gives up every file, by name too: deleting or emptying one takes no descriptor, so `lock_down`
/// does not stop it. The system's own sandbox refuses all it can, for the whole process.
#[cfg(target_os = "macos")]
pub fn lock_files() -> io::Result<()> {
    extern "C" {
        fn sandbox_init(profile: *const libc::c_char, flags: u64, error: *mut *mut libc::c_char) -> libc::c_int;
    }
    let mut error = std::ptr::null_mut();
    // SAFETY: the profile ends in a null. The error text is left to the process, which then ends.
    match unsafe { sandbox_init(c"(version 1)(deny default)".as_ptr(), 0, &mut error) } {
        0 => Ok(()),
        _ => Err(io::Error::other("the sandbox refused its profile")),
    }
}

/// The system calls a script's process makes while it runs: its pipes, memory, locks, time, random
/// numbers, signals and its end. A call that is missing here fails, so a new one that the
/// interpreter needs shows in `the_shipped_binary_runs_a_script`.
#[cfg(target_os = "linux")]
const NEEDED: [libc::c_long; 24] = [
    libc::SYS_read, libc::SYS_write, libc::SYS_readv, libc::SYS_writev, libc::SYS_close,
    libc::SYS_brk, libc::SYS_mmap, libc::SYS_munmap, libc::SYS_mremap, libc::SYS_mprotect, libc::SYS_madvise,
    libc::SYS_futex, libc::SYS_sched_yield, libc::SYS_clock_gettime, libc::SYS_gettimeofday, libc::SYS_clock_nanosleep,
    libc::SYS_getrandom,
    libc::SYS_rt_sigaction, libc::SYS_rt_sigprocmask, libc::SYS_rt_sigreturn, libc::SYS_sigaltstack, libc::SYS_restart_syscall,
    libc::SYS_exit, libc::SYS_exit_group,
];

/// Refuses every system call but `NEEDED`, on every thread. A limit on descriptors does not stop
/// a socket, because the process can close one of its pipes and use that number.
/// It relies on `lock_files`, and fails without it.
#[cfg(target_os = "linux")]
fn lock_calls() -> io::Result<()> {
    use std::mem::offset_of;

    /// `AUDIT_ARCH_X86_64` and `AUDIT_ARCH_AARCH64`. The numbers of the calls differ on each.
    const ARCH: u32 = if cfg!(target_arch = "x86_64") {
        0xC000_003E
    } else if cfg!(target_arch = "aarch64") {
        0xC000_00B7
    } else {
        0
    };
    if ARCH == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let op = |code: u32, jt: usize, k: u32| libc::sock_filter { code: code as u16, jt: jt as u8, jf: 0, k };
    let load = |offset: usize| op(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, offset as u32);
    // Skips `jump` instructions when the loaded number is `k`.
    let equal = |k: u32, jump: usize| op(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, jump, k);
    let end = |result: u32| op(libc::BPF_RET | libc::BPF_K, 0, result);
    let refuse = end(libc::SECCOMP_RET_ERRNO | libc::EPERM as u32);

    let mut filter = vec![load(offset_of!(libc::seccomp_data, arch)), equal(ARCH, 1), refuse, load(offset_of!(libc::seccomp_data, nr))];
    filter.extend(NEEDED.iter().enumerate().map(|(index, call)| equal(*call as u32, NEEDED.len() - index)));
    filter.extend([refuse, end(libc::SECCOMP_RET_ALLOW)]);
    let program = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_mut_ptr() };
    // SAFETY: a plain system call. The program and its instructions outlive it.
    let result = unsafe {
        libc::syscall(libc::SYS_seccomp, libc::SECCOMP_SET_MODE_FILTER, libc::SECCOMP_FILTER_FLAG_TSYNC, &program as *const libc::sock_fprog)
    };
    match result {
        0 => Ok(()),
        // The number of a thread that could not take the filter.
        1.. => Err(io::Error::other("a thread refused the filter")),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Gives up what this process does not need, for good. The three descriptors it keeps are its
/// pipes. On macOS `lock_files` has closed the network already, and `Guard` caps the memory.
#[cfg(unix)]
pub fn lock_down() -> io::Result<()> {
    // SAFETY: plain libc calls on this process. Nothing here owns a descriptor above 2: the
    // process has opened none, and any it holds leaked in from the window.
    unsafe {
        for descriptor in 3..4096 {
            libc::close(descriptor);
        }
        #[cfg(target_os = "linux")]
        limit(libc::RLIMIT_DATA, MEMORY_BYTES as libc::rlim_t)?;
        limit(libc::RLIMIT_CORE, 0)?;
        limit(libc::RLIMIT_FSIZE, 0)?;
        limit(libc::RLIMIT_NPROC, 0)?;
        limit(libc::RLIMIT_NOFILE, 3)?;
    }
    // Last, because it refuses the calls above.
    #[cfg(target_os = "linux")]
    lock_calls()?;
    Ok(())
}

/// Sets both the soft and the hard limit, so this process cannot raise it again.
#[cfg(target_os = "linux")]
unsafe fn limit(resource: libc::__rlimit_resource_t, value: libc::rlim_t) -> io::Result<()> {
    set_limit(libc::setrlimit(resource, &libc::rlimit { rlim_cur: value, rlim_max: value }))
}

#[cfg(all(unix, not(target_os = "linux")))]
unsafe fn limit(resource: libc::c_int, value: libc::rlim_t) -> io::Result<()> {
    set_limit(libc::setrlimit(resource, &libc::rlimit { rlim_cur: value, rlim_max: value }))
}

#[cfg(unix)]
fn set_limit(result: libc::c_int) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsStr;
    use std::fs::File;
    use std::io::{self, PipeReader, PipeWriter};
    use std::mem::{size_of, size_of_val};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        SetHandleInformation, ERROR_ALREADY_EXISTS, HANDLE, HANDLE_FLAG_INHERIT,
    };
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, FreeSid, GetTokenInformation, SetTokenInformation, TokenIntegrityLevel,
        TokenIsAppContainer, WinUntrustedLabelSid, PSID, SECURITY_CAPABILITIES,
        SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY,
    };
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECTINFOCLASS, JOBOBJECT_BASIC_UI_RESTRICTIONS,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_UILIMIT_DESKTOP,
        JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
        JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES,
        JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
        JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    };
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess,
        InitializeProcThreadAttributeList, OpenProcessToken, UpdateProcThreadAttribute,
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION,
        PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
        STARTF_FORCEOFFFEEDBACK, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    };

    /// `SE_GROUP_INTEGRITY`, the one attribute an integrity label carries.
    const INTEGRITY: u32 = 0x20;
    /// `PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT`: the stricter kind of AppContainer. It
    /// loses what Windows grants to every app, and Winsock does not start in it.
    const LESS_PRIVILEGED: u32 = 1;
    /// The name of a script's container. Each script has its own, because two processes in one can
    /// read each other's memory. Windows keeps a registry entry for it, and an empty folder under
    /// `%LOCALAPPDATA%\Packages`. A name holds 64 characters at most.
    fn container_name(script: &str) -> Vec<u16> {
        wide(format!("omairc.script.{script}"))
    }

    fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
        text.as_ref().encode_wide().chain([0]).collect()
    }

    fn check(result: i32) -> io::Result<()> {
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// A container's identity, freed on drop.
    struct Sid(PSID);

    impl Drop for Sid {
        fn drop(&mut self) {
            // SAFETY: Windows allocated it for `create_container` or `container`, and it is freed
            // only here. A null is ignored.
            unsafe { FreeSid(self.0) };
        }
    }

    pub fn create_container(script: &str) -> io::Result<()> {
        let name = container_name(script);
        let shown = wide("Omairc script");
        // Windows fails at random when a container is created twice at once, or used half made. This
        // lock holds for the threads of the window and for each `omairc script test`. Dropping the
        // file ends it. Without it the call still works nearly always, so its errors do not matter.
        let _turn = File::create(std::env::temp_dir().join("omairc-script-container.lock"))
            .and_then(|file| file.lock().map(|()| file));
        let mut sid = Sid(ptr::null_mut());
        // SAFETY: the strings end in a null and outlive the call. No capability is asked for.
        let result = unsafe {
            CreateAppContainerProfile(name.as_ptr(), shown.as_ptr(), shown.as_ptr(), ptr::null(), 0, &mut sid.0)
        };
        // The second is `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`.
        if result >= 0 || result as u32 == 0x8007_0000 | ERROR_ALREADY_EXISTS {
            Ok(())
        } else {
            Err(io::Error::other(format!("Windows could not create its container ({result:#x})")))
        }
    }

    fn container(script: &str) -> io::Result<Sid> {
        let name = container_name(script);
        let mut sid = Sid(ptr::null_mut());
        // SAFETY: the name ends in a null and outlives the call.
        let result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid.0) };
        if result >= 0 {
            Ok(sid)
        } else {
            Err(io::Error::other(format!("Windows could not name its container ({result:#x})")))
        }
    }

    /// The extras `CreateProcessW` takes. What each one points at must outlive the list.
    struct Attributes(Vec<usize>);

    impl Attributes {
        fn new(count: u32) -> io::Result<Self> {
            let mut size = 0;
            // SAFETY: the first call only reports the size. It always fails.
            unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), count, 0, &mut size) };
            let mut space = vec![0usize; size.div_ceil(size_of::<usize>())];
            // SAFETY: `space` has the size asked for, and its heap block does not move.
            check(unsafe { InitializeProcThreadAttributeList(space.as_mut_ptr().cast(), count, 0, &mut size) })?;
            Ok(Self(space))
        }

        fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.0.as_mut_ptr().cast()
        }

        fn set<T: ?Sized>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
            // SAFETY: `value` is what `attribute` takes. `Guard::start` keeps it alive.
            check(unsafe {
                UpdateProcThreadAttribute(
                    self.list(),
                    0,
                    attribute as usize,
                    ptr::from_ref(value).cast(),
                    size_of_val(value),
                    ptr::null_mut(),
                    ptr::null(),
                )
            })
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: `new` initialized the list.
            unsafe { DeleteProcThreadAttributeList(self.list()) };
        }
    }

    /// The process, held by its job. Dropping it closes the job, which ends the process.
    pub struct Guard {
        _job: OwnedHandle,
        id: u32,
    }

    impl Guard {
        /// The process is in its container and its job from its first instruction, and inherits
        /// nothing but its two pipes.
        pub(super) fn start(script: &str, exe: &Path, args: &[&str], input: PipeReader, output: PipeWriter) -> io::Result<Self> {
            let job = job()?;
            let sid = container(script)?;
            let pipes = [input.as_raw_handle(), output.as_raw_handle()];
            for pipe in pipes {
                // SAFETY: both pipes are open for this whole function.
                check(unsafe { SetHandleInformation(pipe, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
            }
            let capabilities = SECURITY_CAPABILITIES { AppContainerSid: sid.0, ..Default::default() };
            let jobs = [job.as_raw_handle()];
            let mut attributes = Attributes::new(4)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &LESS_PRIVILEGED)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &pipes)?;
            attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;

            let mut startup = STARTUPINFOEXW::default();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES | STARTF_FORCEOFFFEEDBACK;
            startup.StartupInfo.hStdInput = pipes[0];
            startup.StartupInfo.hStdOutput = pipes[1];
            startup.lpAttributeList = attributes.list();

            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            let mut command = wide(format!("omairc {}", args.join(" ")));
            // Windows finds its own libraries through the first. It wants the second to exist, and
            // points it at the container's own folder.
            let mut environment = wide("LOCALAPPDATA=C:\\");
            environment.extend("SystemRoot=".encode_utf16().chain(wide(&root)).chain([0]));
            let mut process = PROCESS_INFORMATION::default();
            // SAFETY: every pointer is to a value above, which outlives the call, and each string
            // ends in a null. The environment ends in two.
            check(unsafe {
                CreateProcessW(
                    wide(exe).as_ptr(),
                    command.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    1,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                    environment.as_ptr().cast(),
                    wide(&root).as_ptr(),
                    ptr::from_ref(&startup).cast(),
                    &mut process,
                )
            })?;
            // SAFETY: both handles are new and owned here. The job is what holds the process.
            unsafe {
                drop(OwnedHandle::from_raw_handle(process.hThread));
                drop(OwnedHandle::from_raw_handle(process.hProcess));
            }
            Ok(Self { _job: job, id: process.dwProcessId })
        }

        pub fn id(&self) -> u32 {
            self.id
        }
    }

    /// A job object: one process, capped memory, no clipboard or desktop. Closing it ends what is
    /// in it.
    fn job() -> io::Result<OwnedHandle> {
        // SAFETY: a new unnamed job, owned here once the handle is known to be real.
        let job = unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(handle)
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = super::MEMORY_BYTES;
        set(&job, JobObjectExtendedLimitInformation, &limits)?;
        let desktop = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | JOB_OBJECT_UILIMIT_EXITWINDOWS
                | JOB_OBJECT_UILIMIT_GLOBALATOMS
                | JOB_OBJECT_UILIMIT_HANDLES
                | JOB_OBJECT_UILIMIT_READCLIPBOARD
                | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        };
        set(&job, JobObjectBasicUIRestrictions, &desktop)?;
        Ok(job)
    }

    fn set<T>(job: &OwnedHandle, class: JOBOBJECTINFOCLASS, value: &T) -> io::Result<()> {
        // SAFETY: `value` is the structure `class` names, and outlives the call.
        check(unsafe {
            SetInformationJobObject(job.as_raw_handle(), class, ptr::from_ref(value).cast(), size_of::<T>() as u32)
        })
    }

    fn own_token(access: u32) -> io::Result<OwnedHandle> {
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: the token is this process's own, and owned here once the call succeeds.
        unsafe {
            check(OpenProcessToken(GetCurrentProcess(), access, &mut token))?;
            Ok(OwnedHandle::from_raw_handle(token))
        }
    }

    /// Fails unless this process runs in an AppContainer. Nothing can put it in one later.
    pub fn require_container() -> io::Result<()> {
        let token = own_token(TOKEN_QUERY)?;
        let mut contained = 0u32;
        let mut size = 0;
        // SAFETY: this class writes one u32.
        check(unsafe {
            GetTokenInformation(token.as_raw_handle(), TokenIsAppContainer, ptr::from_mut(&mut contained).cast(), 4, &mut size)
        })?;
        if contained == 0 {
            return Err(io::Error::other("this process is not contained"));
        }
        Ok(())
    }

    /// Drops this process to the untrusted integrity level. It cannot go back up.
    pub fn drop_integrity() -> io::Result<()> {
        let token = own_token(TOKEN_ADJUST_DEFAULT)?;
        // A SID holds 32-bit parts, so the buffer is aligned for them.
        let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut size = SECURITY_MAX_SID_SIZE;
        // SAFETY: the label points at `sid`, which outlives it.
        unsafe {
            check(CreateWellKnownSid(WinUntrustedLabelSid, ptr::null_mut(), sid.as_mut_ptr().cast(), &mut size))?;
            let label = TOKEN_MANDATORY_LABEL {
                Label: SID_AND_ATTRIBUTES { Sid: sid.as_mut_ptr().cast(), Attributes: INTEGRITY },
            };
            check(SetTokenInformation(
                token.as_raw_handle(),
                TokenIntegrityLevel,
                ptr::from_ref(&label).cast(),
                size_of::<TOKEN_MANDATORY_LABEL>() as u32 + size,
            ))
        }
    }
}

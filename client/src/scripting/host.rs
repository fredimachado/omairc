//! The window's side: finds the scripts, keeps what the user allowed, and runs each allowed
//! script in its own process. Nothing here trusts that process. Its answers are size-checked,
//! and `authorize` decides everything it does in a conversation.
//! The controller calls `poll` on each tick. No call here waits for a script.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::irc::command::lookup;
use crate::storage::atomicwrite::write_atomic;
use crate::storage::lists::ListBacking;

use super::link::{Launcher, Link, WebReply};
use super::permission::{allows, holds, parse_header, web_host, Access, Place, Rule};
use super::protocol::{
    vars_fit, Action, AskKind, Fields, FromScript, ToScript, MAX_ACTIONS,
    MAX_SOURCE_BYTES, MAX_TIMERS, MAX_VARS_BYTES,
};

mod approval;
mod trial;

/// How often the folder is read again.
const SCAN_EVERY: Duration = Duration::from_secs(1);
/// How long a script may take to answer one event, and to start.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// The most scripts that run at once. Each has a process, with up to 128 MB.
const MAX_RUNNING: usize = 16;
/// The most scripts read from the folder. One that does not run costs only its text, up to 64 KB.
const MAX_SCRIPTS: usize = 200;
/// The most events that wait for one script.
const MAX_QUEUE: usize = 100;
/// A script that fails this many times in a row stops.
const MAX_FAILURES: u32 = 5;
/// How many functions of a script are looked at.
const MAX_FUNCTIONS: usize = 512;
/// How long a command, a menu entry or an answer counts as what the user asked for. Its
/// callbacks may use `here` and ask questions until then.
const ASKED_FOR: Duration = Duration::from_secs(60);
/// The most web requests one script may have under way.
const MAX_WEB: usize = 3;
/// How long a changed variable waits to be saved, so a busy script does not write each time.
const SAVE_AFTER: Duration = Duration::from_secs(5);

/// The user's own action that a call answers.
#[derive(Clone)]
struct Asked {
    /// The conversation it was in. Status is none.
    place: Option<Place>,
    until: Instant,
}

/// What a call answers. A callback of the call answers the same thing.
#[derive(Clone, Default)]
pub struct Origin {
    asked: Option<Asked>,
    event: Fields,
}

impl Origin {
    fn event(event: Fields) -> Self {
        Self { asked: None, event }
    }

    /// The user ran a command or a menu entry in `place`.
    pub fn user(place: Option<Place>, event: Fields, now: Instant) -> Self {
        Self { asked: Some(Asked { place, until: now + ASKED_FOR }), event }
    }

    /// The network and conversation of the first event, where a line for the user shows.
    pub fn happened_in(&self) -> (&str, &str) {
        let field = |name: &str| self.event.get(name).and_then(Value::as_str).unwrap_or_default();
        (field("network"), field("target"))
    }

    /// The user's action, while it still counts.
    fn recent(&self, now: Instant) -> Option<&Asked> {
        self.asked.as_ref().filter(|asked| asked.until > now)
    }
}

/// One call waiting for a script. `result` joins the event's own fields.
struct Call {
    function: String,
    origin: Origin,
    result: Fields,
}

/// One running copy of a script.
struct Runner {
    /// No other copy of any script has this number.
    copy: u64,
    link: Link,
    /// Empty until the script has loaded.
    functions: BTreeSet<String>,
    /// What this copy may do. Networks are ids.
    rules: Vec<Rule>,
    /// When the process must have answered, while it owes an answer.
    due: Option<Instant>,
    /// What the call in progress answers.
    origin: Origin,
}

struct Timer {
    due: Instant,
    function: String,
    /// The fields of the call that set it. Its permission to act `here` is not kept.
    event: Fields,
}

struct WebWait {
    reply: Receiver<WebReply>,
    function: String,
    origin: Origin,
}

/// Lets a burst through, then one each `every`.
struct Bucket {
    burst: u32,
    every: Duration,
    left: u32,
    since: Option<Instant>,
    told: bool,
}

impl Bucket {
    fn new(burst: u32, every: Duration) -> Self {
        Self { burst, every, left: burst, since: None, told: false }
    }

    fn take(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        let earned = (now.saturating_duration_since(since).as_secs() / self.every.as_secs()) as u32;
        if earned > 0 {
            self.left = self.left.saturating_add(earned).min(self.burst);
            self.since = Some(now);
        }
        if self.left == 0 {
            return false;
        }
        self.left -= 1;
        self.told = false;
        true
    }

    /// `take`, with one notice for each run of refusals.
    fn spend(&mut self, name: &str, what: &str, now: Instant, notices: &mut Vec<String>) -> bool {
        let allowed = self.take(now);
        if !allowed && !std::mem::replace(&mut self.told, true) {
            notices.push(format!("{name} is {what} too fast, so some of it was dropped"));
        }
        allowed
    }
}

/// A script's variables, and the file that keeps them. No file keeps them in memory only.
#[derive(Default)]
struct Vars {
    values: Fields,
    file: Option<PathBuf>,
    /// When a change must be on disk.
    save_at: Option<Instant>,
}

impl Vars {
    fn load(file: Option<PathBuf>) -> Self {
        let read = |path: &PathBuf| {
            let mut bytes = Vec::new();
            std::fs::File::open(path).ok()?.take(MAX_VARS_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
            serde_json::from_slice(&bytes).ok().filter(vars_fit)
        };
        let values = file.as_ref().and_then(read).unwrap_or_default();
        Self { values, file, save_at: None }
    }

    fn set(&mut self, values: Fields, now: Instant) {
        if self.values != values && vars_fit(&values) {
            self.values = values;
            self.save_at.get_or_insert(now + SAVE_AFTER);
        }
    }

    /// Writes a change that has waited until `now`, or any change when `now` is `None`.
    fn save(&mut self, now: Option<Instant>) -> io::Result<()> {
        if self.save_at.is_none_or(|at| now.is_some_and(|now| now < at)) {
            return Ok(());
        }
        self.save_at = None;
        match &self.file {
            Some(file) => write_atomic(file, &serde_json::to_vec(&self.values)?),
            None => Ok(()),
        }
    }
}

struct Script {
    stamp: (SystemTime, u64),
    source: String,
    request: Result<Vec<Rule>, String>,
    running: Option<Runner>,
    /// A saved edit that has not finished loading. The old copy runs until it has.
    incoming: Option<Runner>,
    /// It may start, once the launcher is ready and there is room.
    waiting: bool,
    /// Why nothing runs, for `/script`.
    stopped: String,
    /// The request `/script allow` last showed. Only that one can be allowed.
    shown: Option<Vec<Rule>>,
    vars: Vars,
    timers: BTreeMap<String, Timer>,
    web: Vec<WebWait>,
    queue: VecDeque<Call>,
    /// The `on_connect` of each network that this script has not had yet.
    connects: BTreeMap<String, (Place, Fields)>,
    failures: u32,
    last_error: String,
    /// Everything that sends a line to the server.
    sends: Bucket,
    member_lists: Bucket,
    web_gets: Bucket,
}

/// An action the window should carry out, already checked for size but not for permission.
pub struct Request {
    pub script: String,
    pub action: Action,
    pub origin: Origin,
}

/// A question a script wants to show the user.
pub struct Question {
    pub script: String,
    pub kind: AskKind,
    pub text: String,
    /// The copy that asked. No other copy gets the answer.
    copy: u64,
    function: String,
    origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPlace {
    Nick,
    Channel,
}

/// One entry a script adds to a right-click menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub script: String,
    pub label: String,
    /// The copy that added it. A pick reaches no other copy.
    copy: u64,
    function: String,
}

/// The menu and the label a function's name gives it: `menu_nick_give_voice` is "Give voice" on a
/// nick. A name holds only plain letters and digits, so a label can hide nothing.
fn menu_label(function: &str) -> Option<(MenuPlace, String)> {
    let (place, words) = if let Some(words) = function.strip_prefix("menu_nick_") {
        (MenuPlace::Nick, words)
    } else {
        (MenuPlace::Channel, function.strip_prefix("menu_channel_")?)
    };
    let mut label = words.replace('_', " ").trim().to_owned();
    if label.is_empty() || label.len() > 40 || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ') {
        return None;
    }
    label[..1].make_ascii_uppercase();
    Some((place, label))
}

/// The name the grant for every script is kept under. No script can have it (`usable_name`).
const ALL: &str = "*";

/// What the user allowed one script: the header lines shown to them, and the same with ids.
type Grant = Vec<(Rule, Rule)>;

pub struct ScriptHost {
    dir: PathBuf,
    vars_dir: Option<PathBuf>,
    launcher: Box<dyn Launcher>,
    backing: Box<dyn ListBacking>,
    grants: BTreeMap<String, Grant>,
    scripts: BTreeMap<String, Script>,
    next_scan: Option<Instant>,
    notices: Vec<String>,
    question: Option<Question>,
    /// Whether `allow_all` has shown its warning.
    all_shown: bool,
    /// The one script of a trial. The rest of the folder is not read.
    only: Option<String>,
    /// The time in a trial, which moves only when a step skips some. The window has none.
    trial_now: Option<Instant>,
    /// How many copies have started.
    copies: u64,
    /// How many scripts in the folder are over `MAX_SCRIPTS`.
    unread: usize,
}

impl ScriptHost {
    /// `vars_dir` keeps the scripts' variables. With none, they last until the window closes.
    pub fn new(
        dir: PathBuf,
        vars_dir: Option<PathBuf>,
        launcher: Box<dyn Launcher>,
        backing: Box<dyn ListBacking>,
    ) -> Self {
        // A grant that does not read back whole is no grant.
        let grants = backing
            .load()
            .into_iter()
            .filter_map(|(name, lines)| {
                let [line] = lines.as_slice() else { return None };
                Some((name, serde_json::from_str(line).ok()?))
            })
            .collect();
        Self {
            dir,
            vars_dir,
            launcher,
            backing,
            grants,
            scripts: BTreeMap::new(),
            next_scan: None,
            notices: Vec::new(),
            question: None,
            all_shown: false,
            only: None,
            trial_now: None,
            copies: 0,
            unread: 0,
        }
    }

    pub fn now(&self) -> Instant {
        self.trial_now.unwrap_or_else(Instant::now)
    }

    /// The time a script's process is held to. That is the real one, also while a trial's stands
    /// still.
    fn process_now(&self, now: Instant) -> Instant {
        self.trial_now.map_or(now, |_| Instant::now())
    }

    fn vars_file(&self, name: &str) -> Option<PathBuf> {
        Some(self.vars_dir.as_ref()?.join(format!("{name}.json")))
    }

    /// Saves every variable that changed. The window calls it as it closes.
    pub fn save_vars(&mut self) {
        for script in self.scripts.values_mut() {
            // Nobody is left to tell.
            let _ = script.vars.save(None);
        }
    }

    /// The lines for the user since the last call.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// Reads the folder when it is time, moves every script on, and returns what they ask for.
    pub fn poll(&mut self, now: Instant) -> Vec<Request> {
        if self.next_scan.is_none_or(|at| at <= now) {
            self.next_scan = Some(now + SCAN_EVERY);
            self.scan(now);
        }
        let waiting: Vec<String> =
            self.scripts.iter().filter(|(_, script)| script.waiting).map(|(name, _)| name.clone()).collect();
        for name in waiting {
            self.start(&name, now);
        }
        let mut requests = Vec::new();
        let process_now = self.process_now(now);
        for (name, script) in &mut self.scripts {
            script.finish_loading(name, process_now, &mut self.notices);
            script.collect(name, now, process_now, &mut requests, &mut self.notices);
            script.collect_web();
            script.fire_timers(now);
            script.start_next_call(name, process_now, &mut self.notices);
            if let Err(error) = script.vars.save(Some(now)) {
                script.report(name, &format!("its variables could not be saved: {error}"), &mut self.notices);
            }
        }
        let mut left = Vec::new();
        for request in requests {
            let Request { script, action, origin } = request;
            match action {
                Action::WebGet { url, function } => self.web_get(&script, &url, function, origin, now),
                Action::Ask { kind, text, function } => self.ask(&script, kind, text, function, origin, now),
                action => left.push(Request { script, action, origin }),
            }
        }
        left
    }

    fn web_get(&mut self, name: &str, url: &str, function: String, origin: Origin, now: Instant) {
        let Some(script) = self.scripts.get_mut(name) else { return };
        let Some(runner) = &script.running else { return };
        let allowed = web_host(url).filter(|host| holds(&runner.rules, &Rule::Web(host.clone())));
        let Some(host) = allowed else {
            script.report(name, "it may ask only the hosts in its // @web lines, over https", &mut self.notices);
            return;
        };
        if script.web.len() < MAX_WEB && script.web_gets.spend(name, "asking the web", now, &mut self.notices) {
            let reply = self.launcher.web_get(url, &host);
            script.web.push(WebWait { reply, function, origin });
        }
    }

    /// Whether the copy that asked, or that added a menu entry, still runs.
    fn runs(&self, name: &str, copy: u64) -> bool {
        self.scripts.get(name).and_then(|script| script.running.as_ref()).is_some_and(|runner| runner.copy == copy)
    }

    /// `runs`, and tells the user when it does not.
    fn still_runs(&mut self, name: &str, copy: u64) -> bool {
        let runs = self.runs(name, copy);
        if !runs {
            self.notices.push(format!("{name} was changed or stopped in the meantime, so nothing was done"));
        }
        runs
    }

    fn can_answer(&self, question: &Question, now: Instant) -> bool {
        self.runs(&question.script, question.copy) && question.origin.recent(now).is_some()
    }

    fn ask(&mut self, name: &str, kind: AskKind, text: String, function: String, origin: Origin, now: Instant) {
        let taken = self.question.as_ref().is_some_and(|question| self.can_answer(question, now));
        let Some(script) = self.scripts.get_mut(name) else { return };
        let Some(runner) = &script.running else { return };
        let problem = if !holds(&runner.rules, &Rule::Ask) {
            "it may not ask questions without // @ask at the top"
        } else if origin.recent(now).is_none() {
            // Otherwise a chat line could put a window in front of the user.
            "it may ask a question only right after you use its command or menu"
        } else if taken {
            "only one question can wait at a time"
        } else {
            let (script, copy) = (name.to_owned(), runner.copy);
            self.question = Some(Question { script, kind, text, copy, function, origin });
            return;
        };
        script.report(name, problem, &mut self.notices);
    }

    pub fn has_question(&self) -> bool {
        self.question.as_ref().is_some_and(|question| self.runs(&question.script, question.copy))
    }

    /// The question to show now. One that waited too long, or whose copy is gone, is dropped.
    pub fn take_question(&mut self, now: Instant) -> Option<Question> {
        let question = self.question.take()?;
        self.can_answer(&question, now).then_some(question)
    }

    /// Hands the answer to the script. `None` means the user closed the question.
    pub fn answer(&mut self, question: Question, answer: Option<String>, now: Instant) {
        let Question { script, kind, copy, function, origin, .. } = question;
        // Closing a question of a copy that is gone needs no word.
        let runs = if answer.is_some() { self.still_runs(&script, copy) } else { self.runs(&script, copy) };
        if !runs {
            return;
        }
        let value = match kind {
            AskKind::Confirm => Value::Bool(answer.is_some()),
            // The field has no limit of its own.
            AskKind::Text => answer.map_or(Value::Null, |text| text.chars().take(1000).collect::<String>().into()),
        };
        let place = origin.asked.and_then(|asked| asked.place);
        let result = Fields::from_iter([("answer".to_owned(), value)]);
        self.call_back(&script, function, Origin::user(place, origin.event, now), result);
    }

    /// Calls `function` with the result of something `script` asked for.
    pub fn call_back(&mut self, script: &str, function: String, origin: Origin, result: Fields) {
        if let Some(script) = self.scripts.get_mut(script) {
            script.call_back(function, origin, result);
        }
    }

    /// The entries the scripts add to one menu.
    pub fn menu(&self, place: MenuPlace) -> Vec<MenuEntry> {
        let running = self.scripts.iter().filter_map(|(name, script)| Some((name, script.running.as_ref()?)));
        running
            .flat_map(|(name, runner)| runner.functions.iter().map(move |function| (name, runner.copy, function)))
            .filter_map(|(name, copy, function)| {
                let (_, label) = menu_label(function).filter(|(of, _)| *of == place)?;
                Some(MenuEntry { script: name.clone(), label, copy, function: function.clone() })
            })
            .collect()
    }

    pub fn run_menu(&mut self, entry: &MenuEntry, origin: Origin) {
        if !self.still_runs(&entry.script, entry.copy) {
            return;
        }
        if let Some(script) = self.scripts.get_mut(&entry.script) {
            script.queue_event(&entry.function, origin);
        }
    }

    fn scan(&mut self, now: Instant) {
        let mut found = BTreeMap::new();
        // No folder means no scripts.
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "js") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()).filter(|name| usable_name(name)) else {
                continue;
            };
            if self.only.as_ref().is_some_and(|only| only != name) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            if !meta.is_file() {
                continue;
            }
            let stamp = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
            found.insert(name.to_owned(), (path, stamp));
        }
        let notices = &mut self.notices;
        self.scripts.retain(|name, script| {
            let kept = found.contains_key(name);
            if !kept {
                // An editor may replace the file in two steps, so the variables stay.
                let _ = script.vars.save(None);
                notices.push(format!("{name} was removed"));
            }
            kept
        });
        let mut unread = 0;
        for (name, (path, stamp)) in found {
            let known = self.scripts.get(&name);
            if known.is_some_and(|script| script.stamp == stamp) {
                continue;
            }
            if known.is_none() && self.scripts.len() >= MAX_SCRIPTS {
                unread += 1;
                continue;
            }
            // A read that fails is tried again on the next scan.
            if let Ok(source) = read_source(&path) {
                self.install(&name, stamp, source, now);
            }
        }
        if std::mem::replace(&mut self.unread, unread) != unread {
            self.notices.extend(self.unread_line());
        }
    }

    /// What the user hears of scripts over the limit of the folder.
    fn unread_line(&self) -> Option<String> {
        let unread = self.unread;
        (unread > 0).then(|| format!("Omairc reads {MAX_SCRIPTS} scripts at most, so it left out {unread} in the folder"))
    }

    /// Takes a new or edited file. It starts only under a grant that covers what it asks.
    fn install(&mut self, name: &str, stamp: (SystemTime, u64), source: Result<String, String>, now: Instant) {
        let (source, request) = match source {
            Ok(source) => {
                let request = parse_header(&source);
                (source, request)
            }
            Err(problem) => (String::new(), Err(problem)),
        };
        let vars_file = self.vars_file(name);
        let script = self.scripts.entry(name.to_owned()).or_insert_with(|| Script::new(Vars::load(vars_file)));
        script.stamp = stamp;
        script.source = source;
        script.request = request;
        self.start(name, now);
    }

    fn start(&mut self, name: &str, now: Instant) {
        let due = self.process_now(now) + LOAD_TIMEOUT;
        let Some(script) = self.scripts.get_mut(name) else { return };
        script.failures = 0;
        let request = match &script.request {
            Ok(request) => request,
            Err(problem) => {
                let problem = problem.clone();
                script.stop(problem.clone());
                self.notices.push(format!("{name} did not start: {problem}"));
                return;
            }
        };
        let all = self.grants.contains_key(ALL).then(|| vec![Rule::Everything]);
        let rules = all.or_else(|| {
            let grant = self.grants.get(name)?;
            request
                .iter()
                .map(|asked| grant.iter().find(|(shown, _)| shown == asked).map(|(_, rule)| rule.clone()))
                .collect::<Option<Vec<Rule>>>()
        });
        let Some(rules) = rules else {
            script.stop("waiting for you to allow it".to_owned());
            self.notices.push(format!("{name} needs your approval. Type /script allow {name}"));
            return;
        };
        let has_process = |script: &Script| script.running.is_some() || script.incoming.is_some();
        // A new copy of a script that runs takes the place of the old one.
        let others = self.scripts.iter().filter(|(other, script)| *other != name && has_process(script)).count();
        let Some(script) = self.scripts.get_mut(name) else { return };
        if others >= MAX_RUNNING {
            let full = format!("waiting, because {MAX_RUNNING} scripts run already. It starts when one of them stops");
            if script.stopped != full {
                self.notices.push(format!("{name} is {full}"));
            }
            script.stopped = full;
            script.waiting = true;
            return;
        }
        script.waiting = !self.launcher.ready(name);
        if script.waiting {
            script.stopped = "waiting for the system to set up its sandbox".to_owned();
            return;
        }
        match self.launcher.launch(name) {
            Ok(link) => {
                link.tell(&ToScript::Load { source: script.source.clone() });
                self.copies += 1;
                script.incoming = Some(Runner {
                    copy: self.copies,
                    link,
                    functions: BTreeSet::new(),
                    rules,
                    due: Some(due),
                    origin: Origin::default(),
                });
            }
            Err(error) => {
                script.stop(format!("its process could not start: {error}"));
                self.notices.push(format!("{name} did not start: its process could not start: {error}"));
            }
        }
    }

    /// Hands an event to every script that may read `place` and has `function`.
    pub fn event(&mut self, function: &str, place: &Place, event: &Fields) {
        for script in self.scripts.values_mut() {
            let Some(runner) = &script.running else { continue };
            if runner.functions.contains(function) && allows(&runner.rules, Access::Read, place, None) {
                script.queue_event(function, Origin::event(event.clone()));
            }
        }
    }

    /// A network registered. A script that runs, or that is still on its way to running, gets its
    /// `on_connect` once. One the user allows later does not.
    pub fn connected(&mut self, place: &Place, event: &Fields) {
        for script in self.scripts.values_mut() {
            if script.running.is_some() || script.incoming.is_some() || script.waiting {
                script.connects.insert(place.network_id.clone(), (place.clone(), event.clone()));
            }
        }
    }

    /// Drops each `on_connect` that still waits for a network that is no longer registered.
    pub fn forget_connects(&mut self, registered: impl Fn(&str) -> bool) {
        for script in self.scripts.values_mut() {
            script.connects.retain(|network_id, _| registered(network_id));
        }
    }

    pub fn has_command(&self, name: &str) -> bool {
        let function = format!("cmd_{}", name.to_lowercase());
        self.scripts.values().filter_map(|script| script.running.as_ref()).any(|runner| runner.functions.contains(&function))
    }

    /// Runs `/name` in the first script that adds it. False when none does.
    pub fn command(&mut self, name: &str, origin: Origin) -> bool {
        let function = format!("cmd_{}", name.to_lowercase());
        for script in self.scripts.values_mut() {
            if script.running.as_ref().is_some_and(|runner| runner.functions.contains(&function)) {
                script.queue_event(&function, origin);
                return true;
            }
        }
        false
    }

    /// Whether `script` may do something that needs `access` at `place` now. Counts it when it may.
    /// `origin` is what it answers, and carries `here` for as long as the user's action counts.
    pub fn authorize(&mut self, name: &str, access: Access, place: &Place, origin: &Origin, now: Instant) -> bool {
        let Some(script) = self.scripts.get_mut(name) else { return false };
        let Some(runner) = &script.running else { return false };
        let here = origin.recent(now).and_then(|asked| asked.place.as_ref());
        if !allows(&runner.rules, access, place, here) {
            let error = format!("it may not {access} {}", place.target);
            script.report(name, &error, &mut self.notices);
            return false;
        }
        let (bucket, what) = match access {
            Access::Read => (&mut script.member_lists, "asking for member lists"),
            Access::Send | Access::Moderate | Access::Join => (&mut script.sends, "sending"),
        };
        bucket.spend(name, what, now, &mut self.notices)
    }
}

impl Script {
    fn new(vars: Vars) -> Self {
        Self {
            stamp: (SystemTime::UNIX_EPOCH, 0),
            source: String::new(),
            request: Ok(Vec::new()),
            running: None,
            incoming: None,
            waiting: false,
            stopped: String::new(),
            shown: None,
            vars,
            timers: BTreeMap::new(),
            web: Vec::new(),
            queue: VecDeque::new(),
            connects: BTreeMap::new(),
            failures: 0,
            last_error: String::new(),
            sends: Bucket::new(5, Duration::from_secs(2)),
            member_lists: Bucket::new(5, Duration::from_secs(1)),
            web_gets: Bucket::new(5, Duration::from_secs(5)),
        }
    }

    /// Forgets the work in progress. Its callbacks belong to the copy that asked.
    fn forget_work(&mut self) {
        self.timers.clear();
        self.web.clear();
        self.queue.clear();
    }

    /// Queues a call. A full queue drops the newest: the script is far behind already.
    fn queue_event(&mut self, function: &str, origin: Origin) {
        self.push_call(Call { function: function.to_owned(), origin, result: Fields::new() });
    }

    fn call_back(&mut self, function: String, origin: Origin, result: Fields) {
        self.push_call(Call { function, origin, result });
    }

    fn push_call(&mut self, call: Call) {
        if self.running.is_some() && self.queue.len() < MAX_QUEUE {
            self.queue.push_back(call);
        }
    }

    fn stop(&mut self, reason: String) {
        self.running = None;
        self.incoming = None;
        self.waiting = false;
        self.connects.clear();
        self.forget_work();
        self.stopped = reason;
    }

    /// Shows an error once until a different one comes.
    fn report(&mut self, name: &str, error: &str, notices: &mut Vec<String>) {
        let error: String = error.chars().filter(|c| !c.is_control()).take(200).collect();
        if self.last_error != error {
            notices.push(format!("{name}: {error}"));
            self.last_error = error;
        }
    }

    fn fail(&mut self, name: &str, reason: &str, notices: &mut Vec<String>) {
        notices.push(format!("{name} stopped: {reason}. Save it again, or type /script reload {name}"));
        self.stop(format!("stopped, {reason}"));
    }

    /// Swaps in an edited copy once it has loaded. A copy that does not load changes nothing.
    fn finish_loading(&mut self, name: &str, now: Instant, notices: &mut Vec<String>) {
        let Some(incoming) = &self.incoming else { return };
        let problem = match incoming.answer(now) {
            Answer::Waiting => return,
            Answer::Message(FromScript::Loaded { functions }) => {
                let Some(mut runner) = self.incoming.take() else { return };
                for function in functions.into_iter().take(MAX_FUNCTIONS) {
                    if let Some(command) = function.strip_prefix("cmd_").filter(|command| built_in(command)) {
                        notices.push(format!("{name}: /{command} is already a command, so it is skipped"));
                    } else if menu_label(&function).is_some() && !holds(&runner.rules, &Rule::Menu) {
                        notices.push(format!("{name}: {function} needs // @menu at the top, so it is skipped"));
                    } else {
                        runner.functions.insert(function);
                    }
                }
                runner.due = None;
                let warning = if runner.rules.contains(&Rule::Everything) { ", allowed everything" } else { "" };
                self.running = Some(runner);
                self.forget_work();
                self.last_error.clear();
                notices.push(format!("{name} is running{warning}"));
                return;
            }
            Answer::Message(FromScript::Refused { error }) => error,
            Answer::Message(FromScript::Done { .. }) | Answer::Gone => "its process ended".to_owned(),
            Answer::Late => "it took too long to load".to_owned(),
        };
        let problem: String = problem.chars().filter(|c| !c.is_control()).take(200).collect();
        self.incoming = None;
        if self.running.is_some() {
            notices.push(format!("{name} has an error, so the version from before still runs: {problem}"));
        } else {
            self.fail(name, &problem, notices);
        }
    }

    /// Takes the answer to the call in progress, if it has come.
    fn collect(
        &mut self,
        name: &str,
        now: Instant,
        process_now: Instant,
        requests: &mut Vec<Request>,
        notices: &mut Vec<String>,
    ) {
        let Some(runner) = &mut self.running else { return };
        let (actions, vars, error) = match runner.answer(process_now) {
            Answer::Waiting => return,
            Answer::Message(FromScript::Done { actions, vars, error }) if runner.due.is_some() => {
                (actions, vars, error)
            }
            Answer::Message(_) => return self.fail(name, "its process sent something unexpected", notices),
            Answer::Gone => return self.fail(name, "its process ended", notices),
            Answer::Late => return self.fail(name, "it took too long", notices),
        };
        runner.due = None;
        let origin = std::mem::take(&mut runner.origin);
        self.vars.set(vars, now);
        // The interpreter refuses a bad action itself, so only a broken process sends one.
        for action in actions.into_iter().take(MAX_ACTIONS).filter(|action| action.problem().is_none()) {
            match action {
                Action::Timer { name: timer, seconds, function } => {
                    if self.timers.contains_key(&timer) || self.timers.len() < MAX_TIMERS {
                        let due = now + Duration::from_secs(seconds.unsigned_abs());
                        self.timers.insert(timer, Timer { due, function, event: origin.event.clone() });
                    } else {
                        self.report(name, "a timer was refused. A script holds at most 10", notices);
                    }
                }
                Action::StopTimer { name: timer } => {
                    self.timers.remove(&timer);
                }
                action => requests.push(Request { script: name.to_owned(), action, origin: origin.clone() }),
            }
        }
        match error {
            None => self.failures = 0,
            Some(error) => {
                self.failures += 1;
                self.report(name, &error, notices);
                if self.failures >= MAX_FAILURES {
                    self.fail(name, "it failed five times in a row", notices);
                }
            }
        }
    }

    fn collect_web(&mut self) {
        for wait in std::mem::take(&mut self.web) {
            let reply = match wait.reply.try_recv() {
                Ok(reply) => reply,
                Err(TryRecvError::Empty) => {
                    self.web.push(wait);
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err("the request failed".to_owned()),
            };
            let (status, body, error) = match reply {
                Ok((status, body)) => (status, body, String::new()),
                Err(error) => (0, String::new(), error),
            };
            let result: [(&str, Value); 3] = [("status", status.into()), ("body", body.into()), ("error", error.into())];
            let result = result.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
            self.call_back(wait.function, wait.origin, result);
        }
    }

    fn fire_timers(&mut self, now: Instant) {
        let due: Vec<String> =
            self.timers.iter().filter(|(_, timer)| timer.due <= now).map(|(name, _)| name.clone()).collect();
        for name in due {
            if let Some(timer) = self.timers.remove(&name) {
                self.queue_event(&timer.function, Origin::event(timer.event));
            }
        }
    }

    /// The call to make now. An `on_connect` goes first, and one that comes while an edit loads
    /// waits for the edit, so neither copy misses it and only one gets it.
    fn next_call(&mut self) -> Option<Call> {
        while self.incoming.is_none() {
            let Some((_, (place, event))) = self.connects.pop_first() else { break };
            let runner = self.running.as_ref()?;
            if runner.functions.contains("on_connect") && allows(&runner.rules, Access::Read, &place, None) {
                return Some(Call { function: "on_connect".to_owned(), origin: Origin::event(event), result: Fields::new() });
            }
        }
        self.queue.pop_front()
    }

    fn start_next_call(&mut self, name: &str, now: Instant, notices: &mut Vec<String>) {
        if self.running.as_ref().is_none_or(|runner| runner.due.is_some()) {
            return;
        }
        let Some(Call { function, origin, result }) = self.next_call() else { return };
        let Some(runner) = &mut self.running else { return };
        let mut event = origin.event.clone();
        event.extend(result);
        if runner.link.tell(&ToScript::Call { function, event, vars: self.vars.values.clone() }) {
            runner.due = Some(now + CALL_TIMEOUT);
            runner.origin = origin;
        } else {
            self.report(name, "an event was too large, so it was dropped", notices);
        }
    }
}

enum Answer {
    Waiting,
    Message(FromScript),
    /// The process ended, or sent something that is not a message.
    Gone,
    Late,
}

impl Runner {
    fn answer(&self, now: Instant) -> Answer {
        match self.link.from.try_recv() {
            Ok(line) => serde_json::from_slice(&line).map_or(Answer::Gone, Answer::Message),
            Err(TryRecvError::Disconnected) => Answer::Gone,
            Err(TryRecvError::Empty) if self.due.is_some_and(|due| due <= now) => Answer::Late,
            Err(TryRecvError::Empty) => Answer::Waiting,
        }
    }
}

/// Whether Omairc has this command already. `script` is not in the shared catalog, because
/// the TUI has no scripts.
fn built_in(command: &str) -> bool {
    command == "script" || lookup(command).is_some()
}

/// The names a script file may have. They appear in commands and in the settings file.
fn usable_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The file's text, or why it cannot be a script. `Err` means the file could not be read.
fn read_source(path: &Path) -> io::Result<Result<String, String>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(MAX_SOURCE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SOURCE_BYTES {
        return Ok(Err("the file is larger than 64 KB".to_owned()));
    }
    Ok(String::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text".to_owned()))
}

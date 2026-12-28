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
use super::permission::{allows, parse_header, web_host, Access, Place, Rule};
use super::protocol::{
    vars_fit, Action, AskKind, Fields, FromScript, ToScript, MAX_ACTIONS,
    MAX_SOURCE_BYTES, MAX_TIMERS, MAX_VARS_BYTES,
};

/// How often the folder is read again.
const SCAN_EVERY: Duration = Duration::from_secs(1);
/// How long a script may take to answer one event, and to start.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// The most scripts, and the most events that wait for one script.
const MAX_SCRIPTS: usize = 16;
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

    /// The conversation of the user's action, for `here`.
    pub fn here(&self) -> Option<&Place> {
        self.asked.as_ref()?.place.as_ref()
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
    /// It may start, once the launcher is ready.
    waiting: bool,
    /// Why nothing runs, for `/script`.
    stopped: String,
    /// The request `/script allow` last showed. Only that one can be allowed.
    shown: Option<Vec<Rule>>,
    vars: Vars,
    timers: BTreeMap<String, Timer>,
    web: Vec<WebWait>,
    queue: VecDeque<Call>,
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
        }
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
        for (name, script) in &mut self.scripts {
            script.finish_loading(name, now, &mut self.notices);
            script.collect(name, now, &mut requests, &mut self.notices);
            script.collect_web(now);
            script.fire_timers(now);
            script.start_next_call(name, now, &mut self.notices);
            if let Err(error) = script.vars.save(Some(now)) {
                script.report(name, &format!("its variables could not be saved: {error}"), &mut self.notices);
            }
        }
        let mut left = Vec::new();
        for request in requests {
            let Request { script, action, origin } = request;
            match action {
                Action::WebGet { url, function } => self.web_get(&script, &url, function, origin, now),
                Action::Ask { kind, text, function } => {
                    self.ask(Question { script, kind, text, function, origin }, now);
                }
                action => left.push(Request { script, action, origin }),
            }
        }
        left
    }

    fn web_get(&mut self, name: &str, url: &str, function: String, origin: Origin, now: Instant) {
        let Some(script) = self.scripts.get_mut(name) else { return };
        let Some(runner) = &script.running else { return };
        let allowed = web_host(url).filter(|host| runner.rules.contains(&Rule::Web(host.clone())));
        let Some(host) = allowed else {
            script.report(name, "it may ask only the hosts in its // @web lines, over https", &mut self.notices);
            return;
        };
        if script.web.len() < MAX_WEB && script.web_gets.spend(name, "asking the web", now, &mut self.notices) {
            let reply = self.launcher.web_get(url, &host);
            script.web.push(WebWait { reply, function, origin });
        }
    }

    fn ask(&mut self, question: Question, now: Instant) {
        let name = question.script.clone();
        let Some(script) = self.scripts.get_mut(&name) else { return };
        let Some(runner) = &script.running else { return };
        let problem = if !runner.rules.contains(&Rule::Ask) {
            "it may not ask questions without // @ask at the top"
        } else if !question.origin.asked.as_ref().is_some_and(|asked| asked.until > now) {
            // Otherwise a chat line could put a window in front of the user.
            "it may ask a question only right after you use its command or menu"
        } else if self.question.is_some() {
            "only one question can wait at a time"
        } else {
            self.question = Some(question);
            return;
        };
        script.report(&name, problem, &mut self.notices);
    }

    pub fn has_question(&self) -> bool {
        self.question.is_some()
    }

    /// The question to show now. One that waited too long is dropped.
    pub fn take_question(&mut self, now: Instant) -> Option<Question> {
        self.question.take().filter(|question| question.origin.asked.as_ref().is_some_and(|asked| asked.until > now))
    }

    /// Hands the answer to the script. `None` means the user closed the question.
    pub fn answer(&mut self, question: Question, answer: Option<String>, now: Instant) {
        let Question { script, kind, function, origin, .. } = question;
        let value = match kind {
            AskKind::Confirm => Value::Bool(answer.is_some()),
            // The field has no limit of its own.
            AskKind::Text => answer.map_or(Value::Null, |text| text.chars().take(1000).collect::<String>().into()),
        };
        let place = origin.asked.and_then(|asked| asked.place);
        let result = Fields::from_iter([("answer".to_owned(), value)]);
        self.call_back(&script, function, Origin::user(place, origin.event, now), result, now);
    }

    /// Calls `function` with the result of something `script` asked for.
    pub fn call_back(&mut self, script: &str, function: String, origin: Origin, result: Fields, now: Instant) {
        if let Some(script) = self.scripts.get_mut(script) {
            script.call_back(function, origin, result, now);
        }
    }

    /// The entries the scripts add to one menu.
    pub fn menu(&self, place: MenuPlace) -> Vec<MenuEntry> {
        let running = self.scripts.iter().filter_map(|(name, script)| Some((name, script.running.as_ref()?)));
        running
            .flat_map(|(name, runner)| runner.functions.iter().map(move |function| (name, function)))
            .filter_map(|(name, function)| {
                let (_, label) = menu_label(function).filter(|(of, _)| *of == place)?;
                Some(MenuEntry { script: name.clone(), label, function: function.clone() })
            })
            .collect()
    }

    pub fn run_menu(&mut self, entry: &MenuEntry, origin: Origin) {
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
        for (name, (path, stamp)) in found {
            let known = self.scripts.get(&name);
            if known.is_some_and(|script| script.stamp == stamp) {
                continue;
            }
            if known.is_none() && self.scripts.len() >= MAX_SCRIPTS {
                continue;
            }
            // A read that fails is tried again on the next scan.
            if let Ok(source) = read_source(&path) {
                self.install(&name, stamp, source, now);
            }
        }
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
        let rules = self.grants.get(name).and_then(|grant| {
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
        script.waiting = !self.launcher.ready(name);
        if script.waiting {
            script.stopped = "waiting for the system to set up its sandbox".to_owned();
            return;
        }
        match self.launcher.launch(name) {
            Ok(link) => {
                link.tell(&ToScript::Load { source: script.source.clone() });
                script.incoming = Some(Runner {
                    link,
                    functions: BTreeSet::new(),
                    rules,
                    due: Some(now + LOAD_TIMEOUT),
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
    pub fn authorize(&mut self, name: &str, access: Access, place: &Place, here: Option<&Place>, now: Instant) -> bool {
        let Some(script) = self.scripts.get_mut(name) else { return false };
        let Some(runner) = &script.running else { return false };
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

    /// `/script allow`. The first call shows the request and the second, if nothing changed in
    /// between, allows it. `resolve` turns a network's name into its id.
    pub fn allow(&mut self, name: &str, resolve: impl Fn(&str) -> Option<String>, now: Instant) -> Vec<String> {
        let Some(script) = self.scripts.get_mut(name) else {
            return vec![format!("There is no script called {name}")];
        };
        let request = match &script.request {
            Ok(request) => request.clone(),
            Err(problem) => return vec![format!("{name} cannot be allowed: {problem}")],
        };
        let mut grant = Grant::new();
        for asked in &request {
            let mut rule = asked.clone();
            if let Rule::On { network, .. } = &mut rule {
                match resolve(network) {
                    Some(id) => *network = id,
                    None => return vec![format!("{name} names a network you do not have, or two share the name: {network}")],
                }
            }
            grant.push((asked.clone(), rule));
        }
        if script.shown.as_ref() != Some(&request) {
            let mut lines = vec![format!("{name} asks to:")];
            if request.is_empty() {
                lines.push("  run, with no access to any conversation".to_owned());
            }
            lines.extend(request.iter().map(|rule| format!("  {rule}")));
            lines.push(format!("Type /script allow {name} again to agree"));
            script.shown = Some(request);
            return lines;
        }
        script.shown = None;
        self.grants.insert(name.to_owned(), grant);
        self.save_grants();
        self.start(name, now);
        vec![format!("{name} is allowed")]
    }

    /// `/script stop`: stops the script, and forgets the approval and its variables. It works for
    /// a script whose file is gone too.
    pub fn revoke(&mut self, name: &str) -> String {
        let allowed = self.grants.remove(name).is_some();
        if let Some(script) = self.scripts.get_mut(name) {
            script.stop("waiting for you to allow it".to_owned());
            script.vars.values.clear();
            script.vars.save_at = None;
        } else if !allowed {
            return format!("There is no script called {name}");
        }
        self.question.take_if(|question| question.script == name);
        self.save_grants();
        let kept = self.vars_file(name).filter(|file| file.exists());
        if let Some(error) = kept.and_then(|file| std::fs::remove_file(file).err()) {
            return format!("{name} is stopped, but its saved variables could not be deleted: {error}");
        }
        format!("{name} is stopped and no longer allowed")
    }

    pub fn reload(&mut self, name: &str, now: Instant) -> String {
        if !self.scripts.contains_key(name) {
            return format!("There is no script called {name}");
        }
        self.start(name, now);
        format!("Reloading {name}")
    }

    /// The lines `/script` shows.
    pub fn list(&self) -> Vec<String> {
        if self.scripts.is_empty() {
            return vec![format!("No scripts. Put a .js file in {}", self.dir.display())];
        }
        let mut lines = Vec::new();
        for (name, script) in &self.scripts {
            let state = match (&script.running, &script.incoming) {
                (Some(_), _) => "running",
                (None, Some(_)) => "starting",
                (None, None) => &script.stopped,
            };
            lines.push(format!("{name}: {state}"));
            if let Ok(request) = &script.request {
                lines.extend(request.iter().map(|rule| format!("  {rule}")));
            }
            for function in script.running.iter().flat_map(|runner| &runner.functions) {
                if let Some(command) = function.strip_prefix("cmd_") {
                    lines.push(format!("  adds /{command}"));
                } else if let Some((place, label)) = menu_label(function) {
                    let place = if place == MenuPlace::Nick { "a nick" } else { "a channel" };
                    lines.push(format!("  adds \"{label}\" to the menu of {place}"));
                }
            }
        }
        lines
    }

    fn save_grants(&self) {
        let lists = self
            .grants
            .iter()
            .filter_map(|(name, grant)| Some((name.clone(), vec![serde_json::to_string(grant).ok()?])))
            .collect();
        self.backing.save(&lists);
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

    fn call_back(&mut self, function: String, mut origin: Origin, result: Fields, now: Instant) {
        origin.asked = origin.asked.filter(|asked| asked.until > now);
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
                    } else if menu_label(&function).is_some() && !runner.rules.contains(&Rule::Menu) {
                        notices.push(format!("{name}: {function} needs // @menu at the top, so it is skipped"));
                    } else {
                        runner.functions.insert(function);
                    }
                }
                runner.due = None;
                self.running = Some(runner);
                self.forget_work();
                self.last_error.clear();
                notices.push(format!("{name} is running"));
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
    fn collect(&mut self, name: &str, now: Instant, requests: &mut Vec<Request>, notices: &mut Vec<String>) {
        let Some(runner) = &mut self.running else { return };
        let (actions, vars, error) = match runner.answer(now) {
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

    fn collect_web(&mut self, now: Instant) {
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
            self.call_back(wait.function, wait.origin, result, now);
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

    fn start_next_call(&mut self, name: &str, now: Instant, notices: &mut Vec<String>) {
        let Some(runner) = &mut self.running else { return };
        if runner.due.is_some() {
            return;
        }
        let Some(Call { function, origin, result }) = self.queue.pop_front() else { return };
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

//! `omairc script test`: runs one script against a pretend network, and reports what it did.
//! The controller, the permission checks and the script's sandbox are the real ones. The network is
//! a loopback in this process, so nothing here can reach a server, a web site, the user's
//! settings, or a window that is already running.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use crate::demo::answers::demo_server_features;
use crate::demo::seed::{RankPair, SeedChannel, SeedNetwork};
use crate::demo::server::{session_config, DemoServer};
use crate::demo::wire::names_tokens;
use crate::irc::command::ComposerSurface;
use crate::irc::event::ConversationKey;
use crate::irc::world::MessageKind;
use crate::scripting::host::{Question, ScriptHost};
use crate::scripting::link::Launcher;
use crate::scripting::permission::{Rule, Scope};
use crate::scripting::protocol::AskKind;
use crate::scripting::trial::{matches, Offline, Page};
use crate::session::config::SessionConfig;
use crate::session::clock::{Clock, ClockTimer, RealClock};
use crate::session::loopback::LoopbackTransport;

use super::controller::Controller;
use super::transports::NoTransports;

/// The user's nick on every pretend network.
const NICK: &str = "me";
/// Who is in every pretend channel. The user and ann are operators, and cat has voice.
const MEMBERS: &[&str] = &[NICK, "ann", "bob", "cat"];
const RANKS: &[RankPair] = &[
    RankPair { nick: NICK, value: "@" },
    RankPair { nick: "ann", value: "@" },
    RankPair { nick: "cat", value: "+" },
];
/// The frames a script or a typed line can cause. The rest is the client's own housekeeping.
const VERBS: &[&str] = &["PRIVMSG", "NOTICE", "KICK", "MODE", "TOPIC", "JOIN", "PART", "NICK"];
/// How long one step may take. Windows can need long for the first sandbox of all.
const STEP_TIME: Duration = Duration::from_secs(120);
/// The most timers one `wait` runs, so a script that sets a timer each second ends.
const MAX_TIMER_CALLS: usize = 1000;
const MAX_WAIT_SECONDS: u64 = 7 * 86_400;

/// The steps file.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Plan {
    /// The answer to each web address. `*` in an address stands for any text.
    web: BTreeMap<String, Page>,
    steps: Vec<Step>,
}

/// One thing that happens, and what should follow.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Step {
    /// A raw line from the server.
    server: Option<String>,
    /// What the user types.
    r#type: Option<String>,
    /// The label of a right-click entry. `nick` is who was clicked. Without it, the channel was.
    menu: Option<String>,
    /// Text or true answers a question, and false or null closes it.
    #[serde(deserialize_with = "present")]
    answer: Option<Value>,
    /// Seconds to skip.
    wait: Option<u64>,
    nick: Option<String>,
    network: Option<String>,
    r#in: Option<String>,
    expect: Option<Expect>,
}

/// Each list must match in full and in order. One left out is not checked, except `errors`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Expect {
    sent: Option<Vec<String>>,
    shown: Option<Vec<String>>,
    errors: Vec<String>,
    web: Option<Vec<String>>,
    /// `Some(None)` is a `null`: no question may wait.
    #[serde(deserialize_with = "present")]
    question: Option<Option<String>>,
}

/// Keeps a `null` apart from a field that is not there.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(value: D) -> Result<Option<T>, D::Error> {
    T::deserialize(value).map(Some)
}

/// The time stands still, except for what the steps skip, so a test does the same each time. The
/// client's own timers, such as those of a connection, run on the real clock.
struct TrialClock {
    real: RealClock,
    now: Cell<DateTime<Utc>>,
}

impl Clock for TrialClock {
    fn now(&self) -> DateTime<Utc> {
        self.now.get()
    }

    fn fire_due(&self) -> usize {
        self.real.fire_due()
    }

    fn after(&self, delay: Duration, callback: Box<dyn FnOnce()>) -> Box<dyn ClockTimer> {
        self.real.after(delay, callback)
    }
}

/// One network of the trial. Its id is not its name, as with a real one, so a script that mixes
/// them up fails here too.
struct Network {
    name: String,
    world: &'static SeedNetwork,
}

impl Network {
    fn config(&self) -> SessionConfig {
        SessionConfig { name: self.name.clone(), ..session_config(self.world) }
    }
}

/// The networks and channels the header names, so the script runs as it is. A header that names
/// none gets the network `test` with the channel `#test`.
fn pretend(rules: &[Rule]) -> Vec<Network> {
    let mut world: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for rule in rules {
        if let Rule::On { network, scope, .. } = rule {
            let channels = world.entry(network).or_default();
            match scope {
                Scope::Named(name) if demo_server_features().is_channel(name) && !channels.contains(&name.as_str()) => {
                    channels.push(name);
                }
                _ => {}
            }
        }
    }
    if world.is_empty() {
        world.insert("test", Vec::new());
    }
    // A script may name a network by either, and an id goes first. So no id is also a name.
    let names: Vec<&str> = world.keys().copied().collect();
    let ids = (1..).map(|number| format!("network-{number}")).filter(|id| !names.contains(&id.as_str()));
    // The demo's worlds are constants, so these live as long. The process runs one trial.
    fn keep(text: &str) -> &'static str {
        Box::leak(text.to_owned().into_boxed_str())
    }
    world
        .into_iter()
        .zip(ids)
        .map(|((network, mut channels), id)| {
            if channels.is_empty() {
                channels.push("#test");
            }
            let channels: Vec<SeedChannel> = channels
                .into_iter()
                .map(|name| SeedChannel {
                    name: keep(name),
                    topic: "A pretend channel",
                    members: MEMBERS,
                    late_join: &[],
                    away: &[],
                    ranks: RANKS,
                    statuses: &[],
                    lines: &[],
                    mark_read: false,
                })
                .collect();
            let world = Box::leak(Box::new(SeedNetwork {
                network_id: keep(&id),
                nick: NICK,
                welcome: "A pretend network",
                icon_url: "",
                channels: Vec::leak(channels),
                directs: &[],
                directory: &[],
            }));
            Network { name: network.to_owned(), world }
        })
        .collect()
}

/// What followed one step.
struct Outcome {
    sent: Vec<String>,
    shown: Vec<String>,
    errors: Vec<String>,
    web: Vec<String>,
    question: Option<String>,
}

impl Outcome {
    /// Why this is not what was expected.
    fn problem(&self, expect: &Expect) -> Option<String> {
        let lists = [
            ("sent", expect.sent.as_ref(), &self.sent),
            ("shown", expect.shown.as_ref(), &self.shown),
            ("errors", Some(&expect.errors), &self.errors),
            ("web", expect.web.as_ref(), &self.web),
        ];
        for (name, wanted, got) in lists {
            let Some(wanted) = wanted else { continue };
            if wanted.len() != got.len() || !wanted.iter().zip(got).all(|(wanted, got)| matches(wanted, got)) {
                return Some(format!("{name}: expected {}, got {}", json!(wanted), json!(got)));
            }
        }
        let wanted = expect.question.as_ref()?;
        let right = match (wanted, &self.question) {
            (Some(wanted), Some(got)) => matches(wanted, got),
            (wanted, got) => wanted.is_none() && got.is_none(),
        };
        (!right).then(|| format!("question: expected {}, got {}", json!(wanted), json!(self.question)))
    }
}

struct Trial {
    controller: Controller,
    clock: Rc<TrialClock>,
    script: String,
    networks: Vec<Network>,
    asked: Rc<RefCell<Vec<String>>>,
    /// The lines that went to any server, in order.
    sent: Rc<RefCell<Vec<String>>>,
    rest: fn(),
    /// The question on screen.
    question: Option<Question>,
    /// What this step showed so far.
    shown: Vec<String>,
    errors: Vec<String>,
    /// The last row of each conversation.
    rows_seen: HashMap<(String, String), i64>,
}

/// Runs the script in `path` through `plan`. `Err` means it never ran. `rest` waits a moment for
/// the script's process.
pub fn run(path: &Path, plan: Plan, launcher: Box<dyn Launcher>, rest: fn()) -> Result<Value, String> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let offline = Offline::new(launcher, plan.web, Rc::clone(&asked));
    let (host, script, rules) = ScriptHost::for_trial(path, Box::new(offline))?;
    let networks = pretend(&rules);
    let (mut trial, warnings) = Trial::load(host, script, networks, asked, rest)?;
    let functions = trial.controller.scripts.as_ref().and_then(|host| host.functions(&trial.script));
    trial.connect()?;
    let mut connected = trial.outcome();
    connected.errors.splice(0..0, warnings);
    let mut steps = vec![(connected, None, Expect::default())];
    for step in plan.steps {
        let failed = trial.act(&step).err();
        steps.push((trial.outcome(), failed, step.expect.unwrap_or_default()));
    }
    let mut ok = true;
    let steps: Vec<Value> = steps
        .into_iter()
        .enumerate()
        .map(|(number, (outcome, failed, expect))| {
            let failed = failed.or_else(|| outcome.problem(&expect));
            ok &= failed.is_none();
            let Outcome { sent, shown, errors, web, question } = outcome;
            json!({
                "step": number, "sent": sent, "shown": shown, "errors": errors, "web": web,
                "question": question, "failed": failed,
            })
        })
        .collect();
    let world: Vec<Value> = trial
        .networks
        .iter()
        .map(|network| {
            let channels: BTreeMap<&str, Vec<String>> =
                network.world.channels.iter().map(|channel| (channel.name, names_tokens(channel))).collect();
            json!({ "network": network.name, "my_nick": NICK, "channels": channels })
        })
        .collect();
    Ok(json!({
        "ok": ok,
        "script": trial.script,
        "may": rules.iter().map(Rule::to_string).collect::<Vec<_>>(),
        "functions": functions,
        "world": world,
        "steps": steps,
    }))
}

impl Trial {
    /// Loads the script with what its header asks for, as if the user had agreed to it. Returns
    /// what Omairc warned about too, such as a command it has itself.
    fn load(
        host: ScriptHost,
        script: String,
        networks: Vec<Network>,
        asked: Rc<RefCell<Vec<String>>>,
        rest: fn(),
    ) -> Result<(Self, Vec<String>), String> {
        let clock = Rc::new(TrialClock { real: RealClock::new(), now: Cell::new(Utc::now()) });
        let mut controller = Controller::with_parts(clock.clone(), Box::new(NoTransports));
        let demo = Rc::new(DemoServer::new(clock.clone()));
        controller.demo = Some(demo);
        controller.console.record();
        for network in &networks {
            // Known, but not connected yet: a script loads before Omairc connects.
            controller
                .manager
                .create(network.config(), Rc::new(LoopbackTransport::new()), clock.clone())
                .map_err(|error| error.to_string())?;
        }
        controller.enable_scripts(host);
        let mut trial = Self {
            controller,
            clock,
            script,
            networks,
            asked,
            sent: Rc::default(),
            rest,
            question: None,
            shown: Vec::new(),
            errors: Vec::new(),
            rows_seen: HashMap::new(),
        };
        trial.controller.tick();
        let mut said = Vec::new();
        for _ in 0..2 {
            said = trial.controller.script_command(&format!("allow {}", trial.script));
        }
        trial.settle()?;
        let warnings = trial.outcome().errors;
        if trial.controller.scripts.as_ref().and_then(|host| host.functions(&trial.script)).is_none() {
            said.extend(warnings);
            return Err(said.pop().unwrap_or_else(|| "the script did not start".to_owned()));
        }
        Ok((trial, warnings))
    }

    fn connect(&mut self) -> Result<(), String> {
        let Some(demo) = self.controller.demo.clone() else { return Ok(()) };
        for network in &self.networks {
            self.controller.manager.discard(network.world.network_id);
            let transport = Rc::new(LoopbackTransport::new());
            let session = self
                .controller
                .manager
                .create(network.config(), transport.clone(), self.clock.clone())
                .map_err(|error| error.to_string())?;
            demo.start_world(network.world, &session, &transport).map_err(|error| error.to_string())?;
            // Only from here on: registering and joining the channels is not the script's doing.
            let (sent, name) = (Rc::clone(&self.sent), network.name.clone());
            transport.set_observer(Rc::new(move |frame| {
                let frame = String::from_utf8_lossy(frame);
                // The tags are the client's own labels.
                let line = frame.trim_end();
                let line = line.strip_prefix('@').and_then(|line| line.split_once(' ')).map_or(line, |(_, line)| line);
                if VERBS.contains(&line.split(' ').next().unwrap_or_default()) {
                    sent.borrow_mut().push(format!("{name} {line}"));
                }
            }));
        }
        self.settle()
    }

    fn act(&mut self, step: &Step) -> Result<(), String> {
        let actions = [
            step.server.is_some(), step.r#type.is_some(), step.menu.is_some(), step.answer.is_some(), step.wait.is_some(),
        ];
        if actions.iter().filter(|given| **given).count() != 1 {
            return Err("a step has exactly one of server, type, menu, answer and wait".to_owned());
        }
        let network = match &step.network {
            None => &self.networks[0],
            Some(name) => self
                .networks
                .iter()
                .find(|network| network.name == *name)
                .ok_or_else(|| format!("there is no network {name:?}, only those in the script's header"))?,
        };
        let (name, network) = (network.name.clone(), network.world);
        let id = network.network_id;
        if let Some(host) = &mut self.controller.scripts {
            host.forget_errors();
        }
        if let Some(line) = &step.server {
            if line.contains(['\r', '\n', '\0']) || line.is_empty() {
                return Err("server takes one line".to_owned());
            }
            if let Some(demo) = self.controller.demo.clone() {
                demo.inject(id, format!("{line}\r\n").as_bytes());
            }
        } else if let Some(seconds) = step.wait {
            return self.wait(seconds);
        } else if let Some(answer) = &step.answer {
            self.answer(answer)?;
        } else {
            if let Some(question) = &self.question {
                return Err(format!("the script's question {:?} is open. Answer it, or close it with null, before you type or use a menu", question.text));
            }
            let place = step.r#in.as_deref().unwrap_or(network.channels[0].name);
            let key = self.controller.reducer.conversation_key(id, place);
            let Some(place) = self.controller.reducer.find(&key).map(|conversation| conversation.target.clone()) else {
                return Err(format!("there is no conversation {place} on {name}. Type /join for a channel. A line from a nick opens a direct message"));
            };
            let place = place.as_str();
            self.controller.select_conversation(id, place);
            if let Some(line) = &step.r#type {
                self.controller.set_last_error(id, None);
                if !self.controller.submit(ComposerSurface::Conversation, line) {
                    let reason = self.controller.last_error_for(id).unwrap_or("there is nothing to send").to_owned();
                    self.settle()?;
                    return Err(format!("Omairc did not take {line:?}: {reason}"));
                }
            } else if let Some(label) = &step.menu {
                let nick = self.clicked(&key, place, step.nick.as_deref())?;
                let entries = self.controller.script_menu(id, place, nick.as_deref());
                let entry = entries.iter().find(|entry| entry.label == *label).ok_or_else(|| {
                    let labels: Vec<&str> = entries.iter().map(|entry| entry.label.as_str()).collect();
                    format!("that menu has no {label:?}. It has {labels:?}")
                })?;
                self.controller.run_script_menu(entry, id, place, nick.as_deref());
            }
        }
        self.settle()
    }

    /// Whose menu a right click opens, as the window shows the nick. `None` is the channel's own. A
    /// channel lists its members, and a direct message has the menu of its nick.
    fn clicked(&self, key: &ConversationKey, place: &str, nick: Option<&str>) -> Result<Option<String>, String> {
        let features = self.controller.features(&key.network_id);
        let people: Vec<String> = if features.is_channel(place) {
            self.controller.members_of(key).into_iter().map(|member| member.nick).collect()
        } else {
            vec![place.to_owned()]
        };
        let Some(nick) = nick else {
            return Ok((!features.is_channel(place)).then(|| place.to_owned()));
        };
        let who = people.iter().find(|person| features.case_mapping().equals(person, nick));
        who.cloned().map(Some).ok_or_else(|| format!("there is no {nick} to click in {place}, only {people:?}"))
    }

    fn answer(&mut self, answer: &Value) -> Result<(), String> {
        let question = self.question.as_ref().ok_or("the script has asked nothing")?;
        let answer = match (question.kind, answer) {
            (_, Value::Null | Value::Bool(false)) => None,
            (AskKind::Confirm, Value::Bool(true)) => Some(String::new()),
            (AskKind::Text, Value::String(text)) => Some(text.clone()),
            (AskKind::Confirm, _) => return Err("answer this question with true or false".to_owned()),
            (AskKind::Text, _) => return Err("answer this question with text, or null to close it".to_owned()),
        };
        if let Some(question) = self.question.take() {
            self.controller.answer_script_question(question, answer);
        }
        Ok(())
    }

    /// Skips ahead, stopping at each timer on the way.
    fn wait(&mut self, seconds: u64) -> Result<(), String> {
        if seconds > MAX_WAIT_SECONDS {
            return Err(format!("wait takes at most {MAX_WAIT_SECONDS} seconds"));
        }
        let end = self.controller.script_now() + Duration::from_secs(seconds);
        let mut ran = 0;
        loop {
            let timers = self.controller.scripts.as_ref().and_then(|host| host.next_timers(end));
            let (next, count) = timers.unwrap_or((end, 0));
            ran += count;
            if ran > MAX_TIMER_CALLS {
                return Err(format!("the script ran {MAX_TIMER_CALLS} timers in this wait. Wait for less time"));
            }
            let by = next.saturating_duration_since(self.controller.script_now());
            self.clock.now.set(self.clock.now.get() + by);
            if let Some(host) = &mut self.controller.scripts {
                host.skip(by);
            }
            self.settle()?;
            if timers.is_none() {
                return Ok(());
            }
        }
    }

    /// Runs until the script has nothing left to do.
    fn settle(&mut self) -> Result<(), String> {
        let started = Instant::now();
        let mut quiet = 0;
        // An answer from the pretend server arrives a tick later, and may set the script off again.
        while quiet < 3 {
            if started.elapsed() > STEP_TIME {
                return Err("the script did not finish".to_owned());
            }
            self.controller.tick();
            // A log keeps only its newest lines, so one step can push its own first ones out.
            self.collect();
            // The window shows one question at a time.
            if self.question.is_none() {
                self.question = self.controller.take_script_question();
            }
            if self.controller.scripts.as_ref().is_some_and(ScriptHost::busy) {
                quiet = 0;
                (self.rest)();
            } else {
                quiet += 1;
            }
        }
        Ok(())
    }

    /// Keeps the lines the user got since the last call.
    fn collect(&mut self) {
        let named = |id: &str| self.networks.iter().find(|network| network.world.network_id == id).map(|network| &network.name);
        for line in self.controller.console.take_recorded() {
            let Some(name) = named(&line.network_id) else { continue };
            if line.text.starts_with(&format!("[{}] ", self.script)) {
                self.shown.push(format!("{name}/Status {}", line.text));
            } else if self.is_complaint(&line.text) {
                self.errors.push(line.text);
            }
        }
        // A conversation that is gone is left out, because one opened again counts from the start.
        let mut rows_seen = HashMap::new();
        for (key, conversation) in self.controller.reducer.conversations() {
            let Some(name) = named(&key.network_id) else { continue };
            let place = (name.clone(), key.normalized_target.clone());
            let mut last = self.rows_seen.get(&place).copied().unwrap_or(i64::MIN);
            for row in conversation.messages.iter().filter(|row| row.sequence > last) {
                // Lines only the user sees: a script's own, and the answers to typed commands.
                if matches!(row.kind, MessageKind::Whois | MessageKind::Error) {
                    self.shown.push(format!("{name}/{} {}", place.1, row.body));
                }
            }
            last = conversation.messages.iter().map(|row| row.sequence).fold(last, i64::max);
            rows_seen.insert(place, last);
        }
        self.rows_seen = rows_seen;
    }

    /// What happened since the last call.
    fn outcome(&mut self) -> Outcome {
        self.collect();
        Outcome {
            sent: std::mem::take(&mut *self.sent.borrow_mut()),
            shown: std::mem::take(&mut self.shown),
            errors: std::mem::take(&mut self.errors),
            web: std::mem::take(&mut *self.asked.borrow_mut()),
            question: self.question.as_ref().map(|question| question.text.clone()),
        }
    }

    /// Whether a Status line is Omairc telling the user about a problem with the script.
    fn is_complaint(&self, text: &str) -> bool {
        text.strip_prefix(self.script.as_str()).is_some_and(|rest| {
            rest.starts_with([' ', ':']) && !rest.starts_with(" is running") && !rest.starts_with(" needs your approval")
        })
    }
}

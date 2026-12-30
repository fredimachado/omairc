//! Where user scripts meet the conversations (`docs/scripting.md`). The controller decides
//! which lines a script is offered and carries out what it asks. `ScriptHost::authorize` has
//! the last word on everything a script does in a conversation, and runs here, in the window's
//! process.
//! Desktop only, so `/script` and the commands scripts add are not in the shared catalog.

use std::time::Instant;

use serde_json::{json, Value};

use crate::irc::channelmode::IrcChannelModeRequest;
use crate::irc::command::{lookup, CommandOutcome, ComposerSurface};
use crate::irc::event::{Event, ModeEvent};
use crate::irc::jointarget::IrcJoinTarget;
use crate::irc::message::IrcMessage;
use crate::irc::reducer::MemberView;
use crate::irc::servicenick::{is_service_identity, is_service_source, nick_is_routable};
use crate::irc::statusentry;
use crate::irc::viewnotify::ViewNotify;
use crate::scripting::host::{MenuEntry, MenuPlace, Origin, Question, Request, ScriptHost};
use crate::scripting::permission::{Place, PlaceKind};
use crate::scripting::protocol::{Action, Deed, Fields, SendKind};
use crate::session::events::SessionState;

use super::controller::Controller;
use super::send::Outgoing;

/// A line older than this is a bouncer's replay. Scripts see live lines only.
const LIVE_SECONDS: i64 = 60;
/// The most members a script gets in one list, so the list fits one message to it.
const MAX_MEMBERS: usize = 4000;

impl Controller {
    /// Reads the folder at once, so a script the user allowed before is on its way to running
    /// before any network can register.
    pub fn enable_scripts(&mut self, host: ScriptHost) {
        self.scripts = Some(host);
        self.run_scripts();
    }

    /// Moves every script on and carries out what they asked for. The tick calls this.
    pub(super) fn run_scripts(&mut self) {
        // Taken out for the loop, so an action can use the whole controller.
        let Some(mut host) = self.scripts.take() else { return };
        let now = host.now();
        host.forget_connects(|id| self.session(id).is_some_and(|session| session.state() == SessionState::Registered));
        for request in host.poll(now) {
            self.run_script_request(&mut host, request, now);
        }
        for notice in host.take_notices() {
            self.script_status_line(&notice);
        }
        self.scripts = Some(host);
    }

    pub(super) fn save_script_vars(&mut self) {
        if let Some(host) = &mut self.scripts {
            host.save_vars();
        }
    }

    fn run_script_request(&mut self, host: &mut ScriptHost, request: Request, now: Instant) {
        let Request { script, action, origin } = request;
        match action {
            Action::Echo { text } => {
                // The name in front keeps a script from passing its text off as Omairc's.
                let line = format!("[{script}] {text}");
                let (network_id, target) = origin.happened_in();
                let key = (!target.is_empty()).then(|| self.reducer.conversation_key(network_id, target));
                match key.filter(|key| self.reducer.find(key).is_some()) {
                    Some(key) => self.apply_whois_transcript(&key, &line),
                    None => self.script_status_line(&line),
                }
            }
            Action::At { network, target, deed } => {
                let access = deed.access();
                // Only a line can go to a person. Everything else is about a channel.
                let place = self
                    .script_target(&network, &target)
                    .filter(|place| matches!(deed, Deed::Send { .. }) || place.kind == PlaceKind::Channel);
                let Some(place) = place else {
                    self.script_status_line(&format!("{script}: it cannot {access} {target:?} on {network:?}"));
                    return;
                };
                if !host.authorize(&script, access, &place, &origin, now) {
                    return;
                }
                match deed {
                    Deed::Send { kind, text } => self.send_for_script(&place, &text, kind),
                    Deed::Members { function } => {
                        let members = self.members_for_script(&place);
                        host.call_back(&script, function, origin, members);
                    }
                    deed => self.moderate_for_script(&place, deed),
                }
            }
            // The host does these itself.
            Action::Timer { .. } | Action::StopTimer { .. } | Action::WebGet { .. } | Action::Ask { .. } => {}
        }
    }

    /// Changes a channel for a script that may. The server decides whether the user has the rank
    /// for it, and its refusal shows as it does for a typed command.
    fn moderate_for_script(&mut self, place: &Place, deed: Deed) {
        let Some(session) = self.session(&place.network_id) else { return };
        if session.state() != SessionState::Registered {
            return;
        }
        let channel = &place.target;
        match deed {
            Deed::Kick { nick, reason } => session.kick(channel, &nick, &reason),
            Deed::Mode { modes, params } => session.send_channel_mode(&IrcChannelModeRequest {
                channel: channel.clone(),
                modes,
                parameters: params,
                query: false,
            }),
            Deed::Topic { text } => session.set_topic(channel, &text),
            // Unlike `/join`, this does not move the user to the channel.
            Deed::Join => IrcJoinTarget::make(channel, None, self.features(&place.network_id))
                .is_some_and(|target| session.join(&target)),
            Deed::Part => session.part(channel),
            Deed::Send { .. } | Deed::Members { .. } => false,
        };
    }

    /// The channel's members in panel order. Empty when the user is not in it.
    fn members_for_script(&self, place: &Place) -> Fields {
        let features = self.features(&place.network_id);
        let members = self.members_of(&self.reducer.conversation_key(&place.network_id, &place.target));
        let list: Vec<Value> = members
            .iter()
            .take(MAX_MEMBERS)
            .map(|member| {
                json!({
                    "nick": member.nick,
                    "rank": features.member_label(member.ranks, ""),
                    "op": features.is_operator(member.ranks),
                })
            })
            .collect();
        Fields::from_iter([("members".to_owned(), list.into()), ("count".to_owned(), members.len().into())])
    }

    /// Sends one line a script was allowed to send. Unlike a typed line, it does not bring the
    /// user back from away, keep a direct message for the next launch, or move the transcript.
    fn send_for_script(&mut self, place: &Place, text: &str, kind: SendKind) {
        let Some(session) = self.session(&place.network_id) else { return };
        if session.state() != SessionState::Registered {
            return;
        }
        let (written, outgoing) = match kind {
            SendKind::Say => (session.send_privmsg(&place.target, text), Outgoing::Say),
            SendKind::Act => (session.send_action(&place.target, text), Outgoing::Action),
            SendKind::Notice => (session.send_notice(&place.target, text), Outgoing::Notice),
        };
        if written {
            // The echo shows only where a conversation exists, so no script opens one.
            self.echo_if_present(&session, &place.target, text, outgoing);
        }
    }

    /// The one channel or person `target` names, or `None`. IRC takes a list of targets with
    /// commas, which would carry a service past a permission for channels. It also takes a rank
    /// before a channel, as in `+#channel`, which would carry a channel past one for people.
    fn script_target(&self, network: &str, target: &str) -> Option<Place> {
        let network_id = self.script_network(network)?;
        let place = self.script_place(&network_id, target);
        let channel_types = self.features(&network_id).channel_types();
        let single = match place.kind {
            PlaceKind::Channel => !target.contains(|c: char| c == ',' || c.is_whitespace() || c.is_control()),
            _ => {
                nick_is_routable(target)
                    && !target.contains(|c| channel_types.contains(c))
                    && !is_service_identity(target, "", channel_types)
            }
        };
        single.then_some(place)
    }

    fn script_place(&self, network_id: &str, target: &str) -> Place {
        let features = self.features(network_id);
        Place {
            network_id: network_id.to_owned(),
            target: target.to_owned(),
            kind: if features.is_channel(target) { PlaceKind::Channel } else { PlaceKind::Direct },
            mapping: features.case_mapping(),
        }
    }

    /// The id of the network a script names by id, or by a name only one network has.
    fn script_network(&self, name: &str) -> Option<String> {
        let ids = self.known_network_ids();
        if ids.iter().any(|id| id == name) {
            return Some(name.to_owned());
        }
        let mut named = ids.into_iter().filter(|id| self.network_name(id) == name);
        named.next().filter(|_| named.next().is_none())
    }

    /// Offers one live event to the scripts that may read where it happened, once the window
    /// knows of it itself. Lines from services, the user's own lines and replayed lines are never
    /// offered. What a service does to a channel is, because everybody there sees it. `own` is
    /// the user's nick when the line came, which a NICK of theirs has changed by now.
    pub(super) fn offer_to_scripts(&mut self, network_id: &str, own: &str, event: Option<Event>, message: &IrcMessage) {
        let Some(event) = event else { return };
        let says = matches!(event, Event::Message(_) | Event::Action(_) | Event::Notice(_));
        if says && is_service_source(message, self.features(network_id)) {
            return;
        }
        let mapping = self.features(network_id).case_mapping();
        let now = self.clock.now();
        let live = |at: Option<chrono::DateTime<chrono::Utc>>| {
            at.is_none_or(|at| (now - at).num_seconds() < LIVE_SECONDS)
        };
        let is_own = |nick: &str| mapping.equals(nick, own);

        let (function, target, nick, extra): (&str, &str, &str, Vec<(&str, &str)>) = match &event {
            Event::Mode(change) => return self.offer_modes_to_scripts(change, is_own(&change.author)),
            Event::Message(line) if live(line.server_time) && !is_own(&line.author) && !line.only_visible_to_you => {
                ("on_text", &line.target, &line.author, vec![("text", &line.body)])
            }
            Event::Action(line) if live(line.server_time) && !is_own(&line.author) && !line.only_visible_to_you => {
                ("on_action", &line.target, &line.author, vec![("text", &line.body)])
            }
            Event::Notice(line) if live(line.server_time) && !is_own(&line.author) && !line.only_visible_to_you => {
                ("on_notice", &line.target, &line.author, vec![("text", &line.body)])
            }
            Event::Join(join) => ("on_join", &join.channel, &join.nick, vec![]),
            Event::Part(part) => ("on_part", &part.channel, &part.nick, vec![("text", &part.reason)]),
            Event::Kick(kick) => {
                ("on_kick", &kick.channel, &kick.author, vec![("kicked", &kick.target), ("text", &kick.reason)])
            }
            // The topic sent on a join has no author, and changes nothing.
            Event::Topic(topic) if !topic.author.is_empty() && !topic.keep_existing_topic => {
                ("on_topic", &topic.channel, &topic.author, vec![("text", &topic.topic)])
            }
            Event::Quit(quit) => ("on_quit", "", &quit.nick, vec![("text", &quit.reason)]),
            Event::Nick(change) => ("on_nick", "", &change.old_nick, vec![("new_nick", &change.new_nick)]),
            _ => return,
        };
        let me = is_own(nick);
        self.script_event(function, network_id, target, nick, me, &extra);
    }

    /// Offers a MODE line on a channel as one event for each change in it.
    fn offer_modes_to_scripts(&mut self, line: &ModeEvent, me: bool) {
        let features = self.features(&line.network_id).clone();
        if !features.is_channel(&line.target) {
            return;
        }
        for change in features.mode_changes(&line.mode, &line.arguments) {
            let mode = format!("{}{}", if change.grant { '+' } else { '-' }, change.letter);
            // These are the modes with a secret in them, such as the channel's key.
            let secret = features.chan_modes_b().contains(change.letter);
            let text = change.parameter.filter(|_| !secret).unwrap_or_default();
            self.script_event("on_mode", &line.network_id, &line.target, &line.author, me, &[("mode", &mode), ("text", text)]);
        }
    }

    pub(super) fn offer_connect_to_scripts(&mut self, network_id: &str, nick: &str) {
        let place = self.network_place(network_id);
        let event = self.script_fields(network_id, "", nick, true, &[]);
        if let Some(host) = &mut self.scripts {
            host.connected(&place, &event);
        }
    }

    fn network_place(&self, network_id: &str) -> Place {
        Place { kind: PlaceKind::Network, ..self.script_place(network_id, "") }
    }

    /// Queues one event. An empty target is an event of the network itself.
    fn script_event(&mut self, function: &str, network_id: &str, target: &str, nick: &str, me: bool, extra: &[(&str, &str)]) {
        let place = if target.is_empty() { self.network_place(network_id) } else { self.script_place(network_id, target) };
        let event = self.script_fields(network_id, target, nick, me, extra);
        if let Some(host) = &mut self.scripts {
            host.event(function, &place, &event);
        }
    }

    fn script_fields(&self, network_id: &str, target: &str, nick: &str, me: bool, extra: &[(&str, &str)]) -> Fields {
        let mut fields = Fields::new();
        fields.insert("me".to_owned(), me.into());
        fields.insert("network_name".to_owned(), self.network_name(network_id).into());
        fields.insert("my_nick".to_owned(), self.current_nick(network_id).into());
        fields.insert("time".to_owned(), self.clock.now().timestamp().into());
        let features = self.features(network_id);
        if features.is_channel(target) {
            let key = self.reducer.conversation_key(network_id, target);
            let member = |nick: &str| self.reducer.member_view(&key, &features.case_mapping().normalize(nick));
            let is_op = |member: &Option<MemberView>| member.as_ref().is_some_and(|member| features.is_operator(member.ranks));
            let who = member(nick);
            let rank = who.as_ref().map(|who| features.member_label(who.ranks, "")).unwrap_or_default();
            fields.insert("rank".to_owned(), rank.into());
            fields.insert("op".to_owned(), is_op(&who).into());
            fields.insert("my_op".to_owned(), is_op(&member(&self.current_nick(network_id))).into());
        }
        for (name, value) in [("network", network_id), ("target", target), ("nick", nick)].iter().chain(extra) {
            fields.insert((*name).to_owned(), (*value).into());
        }
        fields
    }

    /// Runs `/script`, or a command a script adds. `None` leaves the line to the catalog, which
    /// always wins over a script's command of the same name.
    pub(super) fn script_line(&mut self, surface: ComposerSurface, text: &str) -> Option<CommandOutcome> {
        self.scripts.as_ref()?;
        let line = text.trim().strip_prefix('/')?;
        let (word, args) = line.split_once(' ').unwrap_or((line, ""));
        if word.is_empty() || word.starts_with('/') || lookup(word).is_some() {
            return None;
        }
        if word.eq_ignore_ascii_case("script") {
            let lines = self.script_command(args.trim());
            return Some(self.echo_pref_feedback(surface, &lines.join("\n")));
        }
        let network_id = self.surface_network(surface);
        let here = (surface == ComposerSurface::Conversation && self.selected.is_some())
            .then(|| self.script_place(&network_id, self.selected_target()));
        let target = here.as_ref().map(|place| place.target.clone()).unwrap_or_default();
        let nick = self.current_nick(&network_id);
        let event = self.script_fields(&network_id, &target, &nick, true, &[("args", args.trim())]);
        let origin = Origin::user(here, event, self.script_now());
        let ran = self.scripts.as_mut()?.command(word, origin);
        ran.then_some(CommandOutcome::Sent)
    }

    /// The entries scripts add to the menu of `nick`, or of the channel `target` when no nick is
    /// given. A service has none.
    pub fn script_menu(&self, network_id: &str, target: &str, nick: Option<&str>) -> Vec<MenuEntry> {
        let place = if nick.is_some() { MenuPlace::Nick } else { MenuPlace::Channel };
        let who = nick.unwrap_or(target);
        match &self.scripts {
            Some(host) if self.script_target(network_id, who).is_some() => host.menu(place),
            _ => Vec::new(),
        }
    }

    pub fn run_script_menu(&mut self, entry: &MenuEntry, network_id: &str, target: &str, nick: Option<&str>) {
        let own = self.current_nick(network_id);
        let nick = nick.unwrap_or(&own);
        let me = self.features(network_id).case_mapping().equals(nick, &own);
        let event = self.script_fields(network_id, target, nick, me, &[]);
        let place = self.script_place(network_id, target);
        let origin = Origin::user(Some(place), event, self.script_now());
        if let Some(host) = &mut self.scripts {
            host.run_menu(entry, origin);
        }
    }

    pub fn has_script_question(&self) -> bool {
        self.scripts.as_ref().is_some_and(ScriptHost::has_question)
    }

    pub fn take_script_question(&mut self) -> Option<Question> {
        let now = self.script_now();
        self.scripts.as_mut()?.take_question(now)
    }

    /// `None` means the user closed the question.
    pub fn answer_script_question(&mut self, question: Question, answer: Option<String>) {
        let now = self.script_now();
        if let Some(host) = &mut self.scripts {
            host.answer(question, answer, now);
        }
    }

    /// Whether `text` is exactly a command a script adds, with no argument yet.
    pub fn is_script_command(&self, text: &str) -> bool {
        text.trim().strip_prefix('/').is_some_and(|word| self.scripts.as_ref().is_some_and(|host| host.has_command(word)))
    }

    pub(super) fn script_now(&self) -> Instant {
        self.scripts.as_ref().map_or_else(Instant::now, ScriptHost::now)
    }

    pub(super) fn script_command(&mut self, args: &str) -> Vec<String> {
        let Some(mut host) = self.scripts.take() else { return Vec::new() };
        let now = host.now();
        let lines = match args.split_once(' ').map(|(verb, name)| (verb, name.trim())) {
            Some(("allow", name)) => host.allow(name, |network| self.script_network(network), now),
            None if args == "dangerously-allow-all" => host.allow_all(now),
            Some(("dangerously-allow-all", "off")) => host.stop_allowing_all(now),
            Some(("stop", name)) => vec![host.revoke(name)],
            Some(("reload", name)) => vec![host.reload(name, now)],
            None if args.is_empty() => host.list(),
            _ => vec!["Usage: /script [allow|stop|reload <name>], or /script dangerously-allow-all [off]".to_owned()],
        };
        self.scripts = Some(host);
        lines
    }

    /// Writes a local line to the Status log the user is nearest to.
    fn script_status_line(&mut self, text: &str) {
        let mut network_id = self.focused_network_id().to_owned();
        if network_id.is_empty() {
            network_id = self.network_order().into_iter().next().unwrap_or_default();
        }
        let entry = statusentry::outcome(&network_id, text, self.clock.now());
        self.append_status(entry);
        self.queue(vec![ViewNotify::Status]);
    }
}

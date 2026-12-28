//! What `/script` does: shows what a script asks for, and keeps or takes back the user's approval.

use std::time::Instant;

use crate::scripting::permission::Rule;

use super::{menu_label, Grant, MenuPlace, ScriptHost, ALL};

impl ScriptHost {
    /// `/script allow`. The first call shows the request and the second, if nothing changed in
    /// between, allows it. `resolve` turns a network's name into its id.
    pub fn allow(&mut self, name: &str, resolve: impl Fn(&str) -> Option<String>, now: Instant) -> Vec<String> {
        if self.allows_all() {
            return vec!["Every script is already allowed everything".to_owned()];
        }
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

    /// `/script dangerously-allow-all`: every permission to every script in the folder, now and
    /// later. The sandbox and the limits stay. It takes two calls, like `allow`.
    pub fn allow_all(&mut self, now: Instant) -> Vec<String> {
        if self.allows_all() {
            return vec!["Every script is already allowed everything".to_owned()];
        }
        if !std::mem::replace(&mut self.all_shown, true) {
            return [
                "DANGER: every script in the folder may then act as you, and nothing asks you again. Any of them could:",
                "  read every channel and direct message, and send them to any web site",
                "  write to anybody in your name",
                "  kick, ban, change modes and topics, and join and leave any channel",
                "This covers scripts you add later and every edit, whoever puts the file there:",
            ]
            .map(str::to_owned)
            .into_iter()
            .chain([
                format!("  {}", self.dir.display()),
                "Type /script dangerously-allow-all again to agree. Add off to end it".to_owned(),
            ])
            .collect();
        }
        self.all_shown = false;
        self.grants.insert(ALL.to_owned(), vec![(Rule::Everything, Rule::Everything)]);
        self.save_grants();
        self.start_all(now);
        vec!["Every script is allowed everything".to_owned()]
    }

    /// Goes back to asking. A script allowed on its own goes on with only that.
    pub fn stop_allowing_all(&mut self, now: Instant) -> Vec<String> {
        self.all_shown = false;
        if self.grants.remove(ALL).is_none() {
            return vec!["Scripts already need your approval".to_owned()];
        }
        self.save_grants();
        // None of them outlives the approval, even if its new copy fails to load.
        self.question = None;
        for script in self.scripts.values_mut() {
            script.stop("starting again".to_owned());
        }
        self.start_all(now);
        vec!["Scripts need your approval again".to_owned()]
    }

    fn allows_all(&self) -> bool {
        self.grants.contains_key(ALL)
    }

    fn start_all(&mut self, now: Instant) {
        for name in self.scripts.keys().cloned().collect::<Vec<_>>() {
            self.start(&name, now);
        }
    }

    /// `/script stop`: stops the script, and forgets the approval and its variables. It works for
    /// a script whose file is gone too.
    pub fn revoke(&mut self, name: &str) -> String {
        let all = self.allows_all();
        // `*` is no script, so `/script stop *` does not touch the grant for all of them.
        let allowed = name != ALL && self.grants.remove(name).is_some();
        if let Some(script) = self.scripts.get_mut(name) {
            script.stop(if all { "stopped" } else { "waiting for you to allow it" }.to_owned());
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
        if all {
            return format!("{name} is stopped until you save it, or open Omairc again. To keep it off, move it out of the folder");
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
        if self.allows_all() {
            lines.push("DANGER: every script is allowed everything. /script dangerously-allow-all off ends it".to_owned());
        }
        for (name, script) in &self.scripts {
            let state = match (&script.running, &script.incoming) {
                (Some(_), _) => "running",
                (None, Some(_)) => "starting",
                (None, None) => &script.stopped,
            };
            lines.push(format!("{name}: {state}"));
            if let (false, Ok(request)) = (self.allows_all(), &script.request) {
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

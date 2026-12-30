//! What `omairc script test` needs from the host: one script instead of a folder, and time that
//! can skip ahead.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::scripting::link::Launcher;
use crate::scripting::permission::{parse_header, Rule};
use crate::storage::lists::IniListBacking;
use crate::storage::Backing;

use super::{read_source, usable_name, ScriptHost};

impl ScriptHost {
    /// A host for the one script in `path`, with its name and what it asks for. It keeps nothing.
    pub fn for_trial(path: &Path, launcher: Box<dyn Launcher>) -> Result<(Self, String, Vec<Rule>), String> {
        let shown = path.display();
        let path = std::fs::canonicalize(path).map_err(|error| format!("cannot open {shown}: {error}"))?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str()?.strip_suffix(".js"))
            .filter(|name| usable_name(name))
            .ok_or_else(|| format!("{shown}: a script is a .js file with a name of a-z, 0-9, - and _, up to 32 characters"))?
            .to_owned();
        let source = read_source(&path).map_err(|error| format!("cannot read {shown}: {error}"))??;
        let rules = parse_header(&source)?;
        let dir = path.parent().unwrap_or(&path).to_owned();
        let backing = IniListBacking::new(Backing::Ephemeral, "scriptGrants", "allowed");
        let mut host = Self::new(dir, None, launcher, Box::new(backing));
        host.only = Some(name.clone());
        host.trial_now = Some(Instant::now());
        Ok((host, name, rules))
    }

    pub fn skip(&mut self, by: Duration) {
        self.trial_now = self.trial_now.map(|now| now + by);
    }

    /// When the next timers are due, if that is by `end`, and how many are due then.
    pub fn next_timers(&self, end: Instant) -> Option<(Instant, usize)> {
        let timers = || self.scripts.values().flat_map(|script| script.timers.values());
        let due = timers().map(|timer| timer.due).min().filter(|due| *due <= end)?;
        Some((due, timers().filter(|timer| timer.due == due).count()))
    }

    /// Whether a script is starting, or has anything left to do that is not a timer.
    pub fn busy(&self) -> bool {
        self.scripts.values().any(|script| {
            script.waiting
                || script.incoming.is_some()
                || !script.queue.is_empty()
                || !script.connects.is_empty()
                || !script.web.is_empty()
                || script.running.as_ref().is_some_and(|runner| runner.due.is_some())
        })
    }

    /// The functions Omairc may call in `name`, if it runs.
    pub fn functions(&self, name: &str) -> Option<Vec<String>> {
        Some(self.scripts.get(name)?.running.as_ref()?.functions.iter().cloned().collect())
    }

    /// Reports the next error even when it is the same as the last one, or about the same limit.
    pub fn forget_errors(&mut self) {
        for script in self.scripts.values_mut() {
            script.last_error.clear();
            for bucket in [&mut script.sends, &mut script.member_lists, &mut script.web_gets] {
                bucket.told = false;
            }
        }
    }
}

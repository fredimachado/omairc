//! App quit shutdown, per-network disconnect, and the connection status and last-error
//! fields the shell and Connect read (`Controller.Shutdown` and friends in the TUI).

use crate::irc::viewnotify::ViewNotify;

use super::controller::{Controller, KeychainWait};
use super::snapshots::state_text;

impl Controller {
    /// Stops every session as the app quits, so each refreshes its STS expiry on the way out
    /// (`Controller.Shutdown` in the TUI). Unlike `disconnect`, it sends no QUIT.
    pub fn shutdown(&mut self) {
        self.manager.stop_all();
        self.save_script_vars();
    }

    /// Sends QUIT and stops `network_id`'s session (`Disconnect`). Returns false when
    /// the network has no session or the session was already idle.
    pub fn disconnect(&mut self, network_id: &str) -> bool {
        self.disconnect_with_reason(network_id, "")
    }

    /// Sends QUIT with `reason` and stops `network_id`'s session. `/disconnect <reason>` and
    /// `/quit <reason>` run through here, as does `disconnect`. A bouncer takes the networks
    /// behind it down too.
    pub(super) fn disconnect_with_reason(&mut self, network_id: &str, reason: &str) -> bool {
        self.pump();
        let mut stopped = self
            .manager
            .find(network_id)
            .is_some_and(|session| session.quit(reason));
        if stopped {
            self.queue(vec![ViewNotify::Status]);
            self.pump();
        }
        self.bouncer_restarts.remove(network_id);
        for child in self.bouncer_child_ids(network_id) {
            stopped |= self.disconnect_with_reason(&child, reason);
        }
        stopped
    }

    /// Whether `network_id` can be disconnected: its session is live or reconnecting, so
    /// Disconnect has something to stop. Connecting
    /// counts as live, as it does in Qt. False for a network with no session. A bouncer counts
    /// while any network behind it does.
    pub fn can_disconnect(&self, network_id: &str) -> bool {
        self.manager.is_live(network_id)
            || self
                .bouncer_child_ids(network_id)
                .iter()
                .any(|child| self.manager.is_live(child))
    }

    /// Whether `start` left `network_id` waiting on a keychain read, so it connects as soon
    /// as the read settles. Apply counts that as started.
    pub fn connects_after_keychain(&self, network_id: &str) -> bool {
        self.keychain_waits.get(network_id) == Some(&KeychainWait::StartupConnect)
    }

    /// The connection word for `network_id`, or for the focused network when the id
    /// is empty (`ConnectionStatusFor`). A network with no session is Offline.
    pub fn connection_status_for(&self, network_id: &str) -> &'static str {
        let id = if network_id.is_empty() {
            self.focused_network_id()
        } else {
            network_id
        };
        match self.manager.find(id) {
            Some(session) => state_text(session.state()),
            None => "Offline",
        }
    }

    /// The last error recorded for `network_id` (`LastErrorFor`), if any.
    pub fn last_error_for(&self, network_id: &str) -> Option<&str> {
        self.last_errors.get(network_id).map(String::as_str)
    }

    /// Records or clears a network's last error (`setLastError`). An empty or `None`
    /// message clears it.
    pub fn set_last_error(&mut self, network_id: &str, message: Option<String>) {
        match message {
            Some(message) if !message.is_empty() => {
                self.last_errors.insert(network_id.to_owned(), message);
            }
            _ => {
                self.last_errors.remove(network_id);
            }
        }
    }
}

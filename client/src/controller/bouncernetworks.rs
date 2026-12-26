//! The networks behind a bouncer login (`soju.im/bouncer-networks`). A saved profile that is
//! bound to no network is the control connection. Each network it lists gets a connection of
//! its own, bound with `BOUNCER BIND`, and its own sidebar section under the profile. Such a
//! network has no profile: it logs in with its bouncer's, and the bouncer keeps its channels.
//! Mirrors `tui/internal/controller/bouncernetworks.go`.

use crate::irc::bouncer::{BouncerNetwork, BouncerNetworkState};
use crate::irc::secretpolicy::allows_sentence;
use crate::irc::viewnotify::ViewNotify;
use crate::storage::profilestore::Profile;

use super::controller::Controller;

/// One network of a bouncer login, as the control connection last described it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BouncerChild {
    pub(super) network_id: String,
    pub(super) network: BouncerNetwork,
}

impl BouncerChild {
    /// The name the sidebar shows: the network's own, else its host, else its id.
    pub(super) fn name(&self) -> String {
        [&self.network.name, &self.network.host, &self.network.net_id]
            .into_iter()
            .map(|name| name.trim())
            .find(|name| !name.is_empty())
            .unwrap_or_default()
            .to_owned()
    }
}

/// The network id of `net_id` behind the profile `parent`. It is stable, because the sidebar
/// layout, open queries and transcripts are saved under it. A saved profile's id has no dot.
/// The server picks the netid, so anything but an ASCII letter, a digit or a dash is written
/// as `_` and two hex digits: the id is safe in a settings group and two netids never share one.
pub(super) fn child_network_id(parent: &str, net_id: &str) -> String {
    let mut id = format!("{parent}.");
    for byte in net_id.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            id.push(char::from(byte));
        } else {
            id.push_str(&format!("_{byte:02x}"));
        }
    }
    id
}

/// Whether `network_id` is one a network behind the profile `parent` would have, known or not.
pub(super) fn is_child_id_of(network_id: &str, parent: &str) -> bool {
    network_id
        .strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('.'))
}

impl Controller {
    /// The bouncer network `network_id` names, with the profile it belongs to.
    pub(super) fn bouncer_child(&self, network_id: &str) -> Option<(&str, &BouncerChild)> {
        self.bouncers.iter().find_map(|(parent, children)| {
            children
                .iter()
                .find(|child| child.network_id == network_id)
                .map(|child| (parent.as_str(), child))
        })
    }

    /// The ids of the networks behind the profile `parent`, in the bouncer's order.
    pub(super) fn bouncer_child_ids(&self, parent: &str) -> Vec<String> {
        self.bouncers
            .get(parent)
            .into_iter()
            .flatten()
            .map(|child| child.network_id.clone())
            .collect()
    }

    /// The saved network whose Connect settings `network_id` uses: the bouncer's for a network
    /// behind one, else itself.
    pub fn profile_network(&self, network_id: &str) -> String {
        self.bouncer_child(network_id)
            .map_or(network_id, |(parent, _)| parent)
            .to_owned()
    }

    /// The profile `network_id` logs in with.
    pub(super) fn connection_profile(&self, network_id: &str) -> Option<&Profile> {
        let owner = self
            .bouncer_child(network_id)
            .map_or(network_id, |(parent, _)| parent);
        self.profiles.get(owner)
    }

    /// Why a network behind a bouncer is not up although our connection to the bouncer is: the
    /// bouncer's error, else `Connecting` or `Offline`. `None` when it is up, or when
    /// `network_id` is no such network. An error that may hold a secret is not shown.
    pub fn bouncer_problem(&self, network_id: &str) -> Option<String> {
        let (_, child) = self.bouncer_child(network_id)?;
        let word = match child.network.state {
            BouncerNetworkState::Connected => return None,
            BouncerNetworkState::Connecting => Some("Connecting"),
            BouncerNetworkState::Disconnected => Some("Offline"),
            BouncerNetworkState::Unknown => None,
        };
        let error = child.network.error.trim();
        if !error.is_empty() && allows_sentence(error, self.features(network_id).channel_types()) {
            return Some(error.to_owned());
        }
        word.map(str::to_owned)
    }

    /// Takes the lists the control connections reported since the last pump. This runs after
    /// the pump and not in it: dropping a network discards its session, and events the pump
    /// already drained from that session would bring the network back.
    pub(super) fn apply_bouncer_lists(&mut self) {
        while let Some((parent, networks)) = self.bouncer_lists.pop_first() {
            self.sync_bouncer_networks(&parent, networks);
        }
    }

    /// Makes the networks behind `parent` match the bouncer's list. A new one connects, and one
    /// that is gone is forgotten. The others keep their connection, unless the bouncer itself
    /// was started afresh: then all of them start.
    fn sync_bouncer_networks(&mut self, parent: &str, networks: Vec<BouncerNetwork>) {
        // Only a saved profile has the login the other connections need.
        if !self.profiles.contains_key(parent) {
            return;
        }
        let restart = self.bouncer_restarts.remove(parent);
        self.keep_bouncer_passwords(parent, &networks);
        let children: Vec<BouncerChild> = networks
            .into_iter()
            .map(|network| BouncerChild {
                network_id: child_network_id(parent, &network.net_id),
                network,
            })
            .collect();
        let before = self.bouncer_child_ids(parent);
        let now: Vec<String> = children.iter().map(|child| child.network_id.clone()).collect();
        self.bouncers.insert(parent.to_owned(), children);
        self.queue(vec![ViewNotify::Conversations, ViewNotify::Status]);
        let focused = self.focused_network_id().to_owned();
        for gone in before.iter().filter(|id| !now.contains(id)) {
            self.forget_network(gone);
            // What was on screen went with it, so its bouncer's Status takes the place.
            if focused == *gone {
                self.open_status(parent);
            }
        }
        for network_id in now {
            if restart || !before.contains(&network_id) {
                self.start(&network_id);
            }
        }
    }

    /// Forgets every network behind `parent`, which stops being their bouncer.
    pub(super) fn forget_bouncer_networks(&mut self, parent: &str) {
        self.bouncer_lists.remove(parent);
        self.bouncer_restarts.remove(parent);
        for child in self.bouncers.remove(parent).unwrap_or_default() {
            self.forget_network(&child.network_id);
        }
    }

    /// `order` with each bouncer's networks directly under it, wherever they were.
    pub(super) fn with_bouncer_networks(&self, order: Vec<String>) -> Vec<String> {
        order
            .into_iter()
            .filter(|id| self.bouncer_child(id).is_none())
            .flat_map(|id| {
                let children = self.bouncer_child_ids(&id);
                std::iter::once(id).chain(children)
            })
            .collect()
    }
}

//! `soju.im/bouncer-networks` on one connection: the listing batch, the changes the server
//! pushes, and the Status lines soju leaves to the client.
//! Mirrors `tui/internal/session/bouncer.go`.

use super::events::Severity;
use super::session::{lifecycle_event, Core};
use crate::irc::bouncer::{BouncerNetwork, BouncerNetworkState, BOUNCER_NETWORKS_TYPE};
use crate::irc::capability::IrcCapability;
use crate::irc::message::IrcMessage;

impl Core {
    /// Whether a batch is a full listing: the initial snapshot, or a LISTNETWORKS reply.
    pub(crate) fn is_bouncer_listing(&self, batch_type: &str) -> bool {
        batch_type.eq_ignore_ascii_case(BOUNCER_NETWORKS_TYPE)
            && self.caps.enabled().contains(IrcCapability::BouncerNetworks)
    }

    /// Handles a `BOUNCER` line outside a listing. No `BOUNCER` line goes further than this:
    /// its attributes can hold a password.
    pub(crate) fn handle_bouncer(&mut self, message: &IrcMessage) {
        if !self.caps.enabled().contains(IrcCapability::BouncerNetworks) {
            return;
        }
        let before = self.bound_network().map(|network| network.state);
        self.bouncer_networks.apply(message);
        self.note_bound_network_state(before);
    }

    /// The network this connection is bound to, if the table has it.
    fn bound_network(&self) -> Option<&BouncerNetwork> {
        self.bouncer_networks.find(self.features.bouncer_net_id()?)
    }

    /// Says on Status that the bound network came up or went down. soju sends a notice for
    /// that, but not to a client that enabled `soju.im/bouncer-networks`. It still sends the
    /// notice for a failure, and the `error` attribute before the state, so a network that
    /// went down with an error is not reported twice.
    fn note_bound_network_state(&mut self, before: Option<BouncerNetworkState>) {
        let Some(network) = self.bound_network() else {
            return;
        };
        if before.is_none() || before == Some(network.state) {
            return;
        }
        let what = match network.state {
            BouncerNetworkState::Connected => "Bouncer connected to",
            BouncerNetworkState::Disconnected if network.error.is_empty() => {
                "Bouncer disconnected from"
            }
            _ => return,
        };
        let name = if network.name.is_empty() {
            self.config.resolved_name()
        } else {
            network.name.clone()
        };
        let entry = lifecycle_event(
            &self.network_id(),
            Severity::Info,
            "bouncer",
            &format!("{what} {name}"),
            self.now(),
        );
        self.emit(entry);
    }
}

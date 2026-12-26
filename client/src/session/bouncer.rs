//! `soju.im/bouncer-networks` on one connection: binding to a network, the listing batch, the
//! changes the server pushes, and the Status lines soju leaves to the client.
//! Mirrors `tui/internal/session/bouncer.go`.

use super::events::{ErrorKind, SessionEvent, SessionState, Severity};
use super::session::{lifecycle_event, Core};
use crate::irc::bouncer::{
    BouncerFailure, BouncerNetwork, BouncerNetworkState, BouncerNetworks, BOUNCER_NETWORKS_TYPE,
};
use crate::irc::capability::IrcCapability;
use crate::irc::commandbuilder;
use crate::irc::message::IrcMessage;

/// The network-row text when a connection could not be bound to its bouncer network.
pub const BIND_UNAVAILABLE_MESSAGE: &str = "The bouncer did not offer its networks";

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
        let known = self.bouncer_networks.clone();
        self.bouncer_networks.apply(message);
        self.note_bound_network_state(before);
        if self.bouncer_networks != known {
            self.publish_bouncer_networks();
        }
    }

    /// Takes a full listing, which replaces everything the table held.
    pub(crate) fn take_bouncer_listing(&mut self, networks: BouncerNetworks) {
        self.bouncer_networks = networks;
        self.bouncer_listed = true;
        self.publish_bouncer_networks();
    }

    pub(crate) fn forget_bouncer_networks(&mut self) {
        self.bouncer_networks = BouncerNetworks::default();
        self.bouncer_listed = false;
    }

    /// Asks for the listing once, for a server that did not send it unasked.
    pub(crate) fn request_bouncer_listing(&mut self) {
        if self.is_bouncer_control()
            && !self.bouncer_listed
            && self.caps.enabled().contains(IrcCapability::BouncerNetworks)
        {
            self.send_command("BOUNCER LISTNETWORKS", "");
        }
    }

    /// Whether this connection is bound to no network, so it speaks for the whole login. An
    /// `account/network` SASL login is bound by the server, which says so in 005.
    fn is_bouncer_control(&self) -> bool {
        self.config.bouncer_net_id.is_empty() && self.features.bouncer_net_id().is_none()
    }

    fn publish_bouncer_networks(&mut self) {
        if !self.bouncer_listed || !self.is_bouncer_control() {
            return;
        }
        let network_id = self.network_id();
        let networks = self.bouncer_networks.networks().to_vec();
        self.emit(SessionEvent::BouncerNetworksChanged {
            network_id,
            networks,
        });
    }

    /// Sends `BOUNCER BIND` for a connection that has a network to bind to. It needs the
    /// capability and a finished SASL login. Without either, registering would leave the
    /// connection on the bouncer itself, so the session fails and this returns false.
    pub(crate) fn bind_bouncer_network(&mut self) -> bool {
        if self.config.bouncer_net_id.is_empty() {
            return true;
        }
        let enabled = self.caps.enabled().contains(IrcCapability::BouncerNetworks);
        if enabled && self.sasl.succeeded {
            let bind = commandbuilder::bouncer_bind(&self.config.bouncer_net_id, &self.features);
            if let Ok(bind) = bind {
                self.send_line(bind.as_bytes());
                self.bouncer_bound = true;
                return true;
            }
        }
        self.fail(ErrorKind::Registration, BIND_UNAVAILABLE_MESSAGE, true);
        false
    }

    /// Fails a welcome that arrived without the bind, as from a server that has no `CAP`.
    pub(crate) fn fail_if_unbound(&mut self) -> bool {
        if self.config.bouncer_net_id.is_empty() || self.bouncer_bound {
            return false;
        }
        self.fail(ErrorKind::Registration, BIND_UNAVAILABLE_MESSAGE, true);
        true
    }

    /// Fails the session when the server refused its bind. soju would go on to register the
    /// connection unbound. Retrying cannot help: the id is wrong or the network is gone.
    pub(crate) fn fail_refused_bind(&mut self, message: &IrcMessage) -> bool {
        if !self.bouncer_bound
            || self.state == SessionState::Registered
            || BouncerFailure::parse(message).is_none()
        {
            return false;
        }
        self.emit_message_received(message.clone());
        let text = self.server_sentence_or(message, "The bouncer refused this network");
        self.fail(ErrorKind::Registration, &text, false);
        true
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

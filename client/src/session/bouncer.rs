//! `soju.im/bouncer-networks` on one connection: binding to a network, the listing batch, the
//! changes the server pushes, and the Status lines soju leaves to the client.
//! Mirrors `tui/internal/session/bouncer.go`.

use std::time::Duration;

use super::events::{ErrorKind, SessionEvent, SessionState, Severity};
use super::session::{lifecycle_event, Core, Session};
use super::timers::TimerSlot;
use crate::irc::bouncer::{
    BouncerEdit, BouncerFailure, BouncerNetwork, BouncerNetworkState, BouncerNetworks,
    BOUNCER_NETWORKS_TYPE,
};
use crate::irc::capability::IrcCapability;
use crate::irc::commandbuilder;
use crate::irc::message::{IrcError, IrcMessage};

/// The network-row text when a connection could not be bound to its bouncer network.
pub const BIND_UNAVAILABLE_MESSAGE: &str = "The bouncer did not offer its networks";

// Why a change to the bouncer's networks did not go through, as the Connect sheet says it.
pub const EDIT_UNAVAILABLE_MESSAGE: &str = "Connect to the bouncer to change its networks";
pub const EDIT_BUSY_MESSAGE: &str = "The bouncer has not answered the last change yet";
pub const EDIT_TOO_LONG_MESSAGE: &str = "These settings are too long to send";
pub const EDIT_UNSENDABLE_MESSAGE: &str = "These settings cannot be sent";
pub const EDIT_UNANSWERED_MESSAGE: &str = "The bouncer did not answer";
pub const EDIT_CUT_OFF_MESSAGE: &str = "The connection to the bouncer was lost";
pub const EDIT_REFUSED_MESSAGE: &str = "The bouncer refused the change";

/// What a refusal that repeats the password shows in place of its description.
const HIDDEN_DESCRIPTION: &str = "***";

impl Session {
    /// Sends a change to the login's networks, on the connection that is bound to none of
    /// them. One change runs at a time, and its end is a `BouncerEditFinished`. An `Err` says
    /// why nothing was sent.
    pub fn edit_bouncer(&self, edit: BouncerEdit) -> Result<(), &'static str> {
        self.locked(|core| core.edit_bouncer(edit))
    }
}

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
        if self.bouncer_edit.as_ref().is_some_and(|edit| edit.is_answered_by(message)) {
            self.finish_bouncer_edit(Ok(message.text_param(1)));
            // A server that does not push changes has to be asked for the new list.
            if !self.caps.enabled().contains(IrcCapability::BouncerNetworksNotify) {
                self.send_command("BOUNCER LISTNETWORKS", "");
            }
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
        self.finish_bouncer_edit(Err(EDIT_CUT_OFF_MESSAGE.to_owned()));
    }

    fn edit_bouncer(&mut self, edit: BouncerEdit) -> Result<(), &'static str> {
        if self.state != SessionState::Registered
            || !self.is_bouncer_control()
            || !self.caps.enabled().contains(IrcCapability::BouncerNetworks)
        {
            return Err(EDIT_UNAVAILABLE_MESSAGE);
        }
        if self.bouncer_edit.is_some() {
            return Err(EDIT_BUSY_MESSAGE);
        }
        let line = commandbuilder::bouncer_edit(&edit, &self.features).map_err(|error| {
            match error {
                IrcError::TooManyBytes => EDIT_TOO_LONG_MESSAGE,
                _ => EDIT_UNSENDABLE_MESSAGE,
            }
        })?;
        self.send_line(line.as_bytes());
        self.bouncer_edit = Some(edit);
        let timeout = Duration::from_millis(self.config.labeled_response_timeout_ms);
        self.arm_timer(TimerSlot::BouncerEdit, timeout);
        Ok(())
    }

    /// Ends the change that is running, if one is: `Ok` with the network's id, or `Err` with
    /// why it failed.
    pub(crate) fn finish_bouncer_edit(&mut self, outcome: Result<String, String>) {
        if self.bouncer_edit.take().is_none() {
            return;
        }
        self.cancel_timer(TimerSlot::BouncerEdit);
        let network_id = self.network_id();
        self.emit(SessionEvent::BouncerEditFinished {
            network_id,
            outcome,
        });
    }

    pub(crate) fn on_bouncer_edit_timeout(&mut self) {
        self.finish_bouncer_edit(Err(EDIT_UNANSWERED_MESSAGE.to_owned()));
    }

    /// Hides the description of a refusal that repeats the password just sent. This runs
    /// before the line goes anywhere, since Status keeps it.
    pub(crate) fn hide_refused_password(&self, message: &mut IrcMessage) {
        let repeats = |edit: &BouncerEdit| edit.repeats_password(message);
        if message.command == "FAIL" && self.bouncer_edit.as_ref().is_some_and(repeats) {
            message.params.truncate(3);
            message.params.push(HIDDEN_DESCRIPTION.into());
        }
    }

    /// Ends the running change when the server refused it. soju leaves the subcommand out of
    /// some refusals, and nothing else is running that they could be for.
    pub(crate) fn handle_bouncer_fail(&mut self, message: &IrcMessage) {
        let Some(edit) = &self.bouncer_edit else {
            return;
        };
        let Some(failure) = BouncerFailure::parse(message) else {
            return;
        };
        if !failure.subcommand.is_empty() && failure.subcommand != edit.subcommand() {
            return;
        }
        let mut reason = self.server_sentence_or(message, EDIT_REFUSED_MESSAGE);
        if reason == HIDDEN_DESCRIPTION {
            reason = EDIT_REFUSED_MESSAGE.to_owned();
        }
        self.finish_bouncer_edit(Err(reason));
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

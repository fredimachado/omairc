//! What a saved profile gives a session: its settings, and the record that tells a later start
//! whether the running session still matches them.

use crate::session::config::SessionConfig;
use crate::storage::credentialstore::{PURPOSE_NICKSERV, PURPOSE_PASSWORD};
use crate::storage::profilestore::Profile;

use super::controller::Controller;
use super::persistence::AppliedSession;

impl Controller {
    /// What Apply compares to decide whether a running session can be kept. The name, the
    /// icon colour, Connect automatically on startup and the list of bouncer networks with a
    /// saved password are left out: the session does not use them (the sidebar names a network
    /// from its profile), so changing them saves
    /// without reconnecting. A network behind a bouncer does not use the profile's channels or
    /// avatar either.
    pub(super) fn applied_session_for(&self, network_id: &str, profile: &Profile) -> AppliedSession {
        let mut applied = Profile {
            name: String::new(),
            icon_color: None,
            connect_on_startup: false,
            bouncer_secrets: Vec::new(),
            ..profile.clone()
        };
        if network_id != profile.network_id {
            applied.autojoin_channels.clear();
            applied.autojoin_keys.clear();
            applied.avatar_url.clear();
        }
        AppliedSession {
            profile: applied,
            password: self.secret_text(profile, PURPOSE_PASSWORD),
            nickserv_password: self.secret_text(profile, PURPOSE_NICKSERV),
        }
    }

    /// Builds and registers a session for a profile through the transport factory. A
    /// refused transport leaves no session, and the start reports the reason.
    pub(super) fn register_session(&mut self, profile: &Profile) {
        if self.manager.find(&profile.network_id).is_some() {
            return;
        }
        let Ok(transport) = self.transports.open(&profile.network_id) else {
            return;
        };
        let config = self.session_config(&profile.network_id, profile);
        if self
            .manager
            .create(config, transport, self.clock.clone())
            .is_ok()
        {
            self.applied_sessions.insert(
                profile.network_id.clone(),
                self.applied_session_for(&profile.network_id, profile),
            );
            self.attach_store_hooks(&profile.network_id);
        }
    }

    /// The session settings a profile gives (`IrcConnection::reconcile`'s config). A network
    /// behind a bouncer binds to its netid and joins nothing: the bouncer keeps its channels.
    pub(super) fn session_config(&self, network_id: &str, profile: &Profile) -> SessionConfig {
        let nick = profile.nick.trim();
        let mut config = SessionConfig::with_defaults(
            &profile.network_id,
            &profile.resolved_name(),
            profile.host.trim(),
            nick,
        );
        config.port = profile.port;
        config.tls_enabled = profile.tls;
        if !profile.username.trim().is_empty() {
            config.username = profile.username.trim().to_owned();
        }
        if !profile.realname.trim().is_empty() {
            config.realname = profile.realname.trim().to_owned();
        }
        config.password = self.secret_text(profile, PURPOSE_PASSWORD);
        config.nickserv_password = self.secret_text(profile, PURPOSE_NICKSERV);
        config.sasl_account = profile.sasl_account();
        if let Some((_, child)) = self.bouncer_child(network_id) {
            config.network_id = child.network_id.clone();
            config.name = child.name();
            config.bouncer_net_id = child.network.net_id.clone();
            return config;
        }
        config.autojoin_channels = profile.autojoin_channels.clone();
        config.autojoin_keys = profile.autojoin_keys.clone();
        config
    }
}

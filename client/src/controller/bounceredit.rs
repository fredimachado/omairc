//! Adding, changing and removing a bouncer's networks from the Connect sheet. The control
//! connection sends the change, and the bouncer's answer settles it: only then is a password
//! stored or deleted. The list itself follows from the bouncer (`bouncernetworks.rs`).
//! Mirrors `tui/internal/connection/bounceredit.go`.

use std::collections::BTreeMap;

use crate::irc::bouncer::{BouncerEdit, BouncerNetwork, BouncerNetworkState};
use crate::irc::viewnotify::ViewNotify;
use crate::session::bouncer::EDIT_UNAVAILABLE_MESSAGE;
use crate::storage::credentialstore::{CredentialKey, CredentialState, PURPOSE_PASSWORD};
use crate::storage::profilestore::Profile;
use crate::util::Secret;

use super::bouncernetworks::child_network_id;
use super::controller::Controller;

/// The changes that wait for an answer, and the answers the Connect sheet has not read yet.
#[derive(Default)]
pub(super) struct BouncerEdits {
    /// The password each bouncer's running change carries, by the bouncer's network id.
    passwords: BTreeMap<String, Option<Secret>>,
    answers: Vec<BouncerAnswer>,
}

/// How a change to a bouncer's networks ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BouncerAnswer {
    /// The bouncer's network id.
    pub bouncer: String,
    /// The changed network's id, or why nothing changed.
    pub outcome: Result<String, String>,
}

/// Where the password of the network `network_id` behind a bouncer is stored. The id alone
/// names it, so a change to the network's host or username, here or on the bouncer, does not
/// lose it.
fn password_key(network_id: &str) -> CredentialKey {
    CredentialKey {
        network_id: network_id.to_owned(),
        username: String::new(),
        host: String::new(),
        purpose: PURPOSE_PASSWORD,
    }
}

impl Controller {
    /// Every listed bouncer with its networks and their ids, in the bouncer's order.
    pub fn bouncer_lists(&self) -> BTreeMap<String, Vec<(String, BouncerNetwork)>> {
        let networks = |children: &Vec<super::bouncernetworks::BouncerChild>| {
            children
                .iter()
                .map(|child| (child.network_id.clone(), child.network.clone()))
                .collect()
        };
        self.bouncers
            .iter()
            .map(|(bouncer, children)| (bouncer.clone(), networks(children)))
            .collect()
    }

    /// Where the bouncer's own connection to a network stands, in words. Empty when the
    /// bouncer does not say.
    pub fn bouncer_network_state(&self, network_id: &str) -> String {
        match self.bouncer_child(network_id) {
            Some((_, child)) if child.network.state == BouncerNetworkState::Connected => {
                "Connected".to_owned()
            }
            _ => self.bouncer_problem(network_id).unwrap_or_default(),
        }
    }

    /// Sends a change to the networks of `bouncer`. The answer comes through
    /// [`Controller::take_bouncer_answers`]. An `Err` says why nothing was sent.
    pub fn edit_bouncer(&mut self, bouncer: &str, edit: BouncerEdit) -> Result<(), String> {
        let session = self.manager.find(bouncer).ok_or(EDIT_UNAVAILABLE_MESSAGE)?;
        let password = edit.password().cloned();
        session.edit_bouncer(edit)?;
        self.bouncer_edits.passwords.insert(bouncer.to_owned(), password);
        self.pump();
        Ok(())
    }

    /// The answers since the last call, in order.
    pub fn take_bouncer_answers(&mut self) -> Vec<BouncerAnswer> {
        std::mem::take(&mut self.bouncer_edits.answers)
    }

    pub(super) fn bouncer_edit_finished(&mut self, bouncer: String, outcome: Result<String, String>) {
        let password = self.bouncer_edits.passwords.remove(&bouncer).flatten();
        if let (Ok(net_id), Some(password)) = (&outcome, password) {
            self.store_bouncer_password(&bouncer, net_id, &password);
        }
        let outcome = outcome.map(|net_id| child_network_id(&bouncer, &net_id));
        self.bouncer_edits.answers.push(BouncerAnswer { bouncer, outcome });
        self.queue(vec![ViewNotify::Status]);
    }

    /// Whether the credential store holds the password of a network behind a bouncer. Only
    /// one set here is known: the bouncer does not say whether it has one.
    pub fn bouncer_password_saved(&self, network_id: &str) -> bool {
        self.bouncer_child(network_id).is_some_and(|(bouncer, child)| {
            self.profiles
                .get(bouncer)
                .is_some_and(|profile| profile.bouncer_secrets.contains(&child.network.net_id))
        })
    }

    /// Stores a network's password, or deletes it when it is empty. The profile records which
    /// networks have one, so removing the bouncer deletes them even while it is offline.
    fn store_bouncer_password(&mut self, bouncer: &str, net_id: &str, password: &Secret) {
        let key = password_key(&child_network_id(bouncer, net_id));
        let state = if password.is_empty() {
            self.delete_key(&key)
        } else {
            // The credential store takes the plaintext: it is the edge the secret is written to.
            self.credentials.write(&key, password.expose())
        };
        let Some(profile) = self.profiles.get_mut(bouncer) else {
            return;
        };
        let before = profile.bouncer_secrets.clone();
        match state {
            CredentialState::Available if !before.iter().any(|id| id == net_id) => {
                profile.bouncer_secrets.push(net_id.to_owned());
            }
            CredentialState::Missing => profile.bouncer_secrets.retain(|id| id != net_id),
            // Nothing outlives this run, or the store refused and what it had is still there.
            _ => {}
        }
        if profile.bouncer_secrets != before {
            let _ = self.profile_store.save(profile);
        }
    }

    /// Deletes the stored passwords of networks the bouncer no longer has.
    pub(super) fn keep_bouncer_passwords(&mut self, bouncer: &str, networks: &[BouncerNetwork]) {
        let gone: Vec<String> = self
            .profiles
            .get(bouncer)
            .map(|profile| profile.bouncer_secrets.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|net_id| !networks.iter().any(|network| network.net_id == *net_id))
            .collect();
        for net_id in gone {
            self.store_bouncer_password(bouncer, &net_id, &Secret::default());
        }
    }

    /// Deletes the stored password of every network behind `profile`, which is leaving or
    /// becoming another login.
    pub(super) fn delete_bouncer_passwords(&mut self, profile: &Profile) {
        for net_id in &profile.bouncer_secrets {
            self.delete_key(&password_key(&child_network_id(&profile.network_id, net_id)));
        }
    }
}

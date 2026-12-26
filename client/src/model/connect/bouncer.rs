//! The networks behind a saved bouncer, as the sheet lists and edits them. They are the
//! bouncer's, not ours: Apply and Remove ask the bouncer, the form is locked until it
//! answers, and the list changes when the bouncer says so.
//! Mirrors `tui/internal/connection/bounceredit.go`.

use super::*;
use crate::irc::bouncer::{BouncerAttributes, BouncerEdit, BouncerNetwork};

/// Shown while the bouncer has not answered yet.
const WAITING_TEXT: &str = "Waiting for the bouncer";
/// What a bouncer's network says about its server password.
const PASSWORD_HELP: &str =
    "The bouncer sends it to the network. It is never shown again. Empty leaves it as it is.";

/// One network behind a bouncer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BouncerRow {
    pub network_id: String,
    pub network: BouncerNetwork,
    /// Where the bouncer's connection to it stands, in words, or empty.
    pub state: String,
    /// Whether its password is in the credential store.
    pub password_saved: bool,
}

impl BouncerRow {
    /// The network as the form shows it. The bouncer has defaults for what it does not say.
    fn profile(&self) -> Profile {
        Profile {
            name: self.network.name.clone(),
            host: self.network.host.clone(),
            port: self.network.connects_to_port().to_string(),
            tls: self.network.uses_tls(),
            nick: self.network.nickname.clone(),
            username: self.network.username.clone(),
            realname: self.network.realname.clone(),
            ..Profile::blank(&self.network_id)
        }
    }
}

/// The change that waits for a bouncer's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BouncerWait {
    bouncer: String,
    removing: bool,
}

impl ConnectState {
    /// The bouncer the selected network is behind, or is being added to.
    pub fn behind(&self) -> Option<&str> {
        match &self.origin {
            DraftOrigin::New { bouncer, .. } => bouncer.as_deref(),
            DraftOrigin::Saved => self.bouncer_row(&self.selected).map(|(bouncer, _)| bouncer),
        }
    }

    fn bouncer_row(&self, network_id: &str) -> Option<(&str, &BouncerRow)> {
        self.bouncers.iter().find_map(|(bouncer, rows)| {
            rows.iter()
                .find(|row| row.network_id == network_id)
                .map(|row| (bouncer.as_str(), row))
        })
    }

    /// Whether `network_id` is a saved network or one behind a bouncer.
    pub(super) fn is_known(&self, network_id: &str) -> bool {
        self.is_saved(network_id) || self.bouncer_row(network_id).is_some()
    }

    /// The network as it is saved, or as its bouncer has it.
    pub(super) fn known_profile(&self, network_id: &str) -> Option<Profile> {
        self.saved
            .iter()
            .find(|profile| profile.network_id == network_id)
            .cloned()
            .or_else(|| self.bouncer_row(network_id).map(|(_, row)| row.profile()))
    }

    /// The rail rows under `bouncer`: its networks, then one that is being added to it.
    pub(super) fn bouncer_rows(&self, bouncer: &str) -> Vec<RailRow> {
        // `unnamed` is what a network with neither a name nor a host goes by.
        let row = |profile: &Profile, stored: bool, unnamed: &str| RailRow {
            network_id: profile.network_id.clone(),
            label: match profile.resolved_name() {
                name if name.is_empty() => unnamed.to_owned(),
                name => name,
            },
            stored,
            behind_bouncer: true,
            selected: profile.network_id == self.selected,
            icon_color: None,
        };
        let mut rows: Vec<RailRow> = self
            .bouncers
            .get(bouncer)
            .into_iter()
            .flatten()
            .map(|listed| {
                let net_id = &listed.network.net_id;
                if listed.network_id == self.selected {
                    row(&self.draft, true, net_id)
                } else {
                    row(&listed.profile(), true, net_id)
                }
            })
            .collect();
        if matches!(&self.origin, DraftOrigin::New { bouncer: Some(parent), .. } if parent == bouncer)
        {
            rows.push(row(&self.draft, false, NEW_NETWORK_LABEL));
        }
        rows
    }

    /// The label of the row that adds a network to `bouncer`.
    pub fn add_to_bouncer_label(&self, bouncer: &str) -> String {
        let name = self.bouncer_name(bouncer);
        format!("+ Add to {name}")
    }

    fn bouncer_name(&self, bouncer: &str) -> String {
        self.known_profile(bouncer)
            .map(|profile| profile.resolved_name())
            .unwrap_or_default()
    }

    /// Starts a new network on `bouncer`, with the Name field asked for focus. Refused when
    /// Add is, and for a network that listed none.
    pub fn add_to_bouncer(&mut self, bouncer: &str) -> bool {
        if !self.can_add() || !self.bouncers.contains_key(bouncer) {
            return false;
        }
        // No listed network has this id: it ends where a netid would start.
        let draft = Profile::blank(&format!("{bouncer}."));
        self.enter_new(draft, Some(bouncer.to_owned()));
        true
    }

    /// Takes the networks the bouncers list now. A draft without edits follows its network,
    /// one with edits keeps them, and a network that is gone leaves its bouncer selected.
    pub fn sync_bouncers(&mut self, bouncers: BTreeMap<String, Vec<BouncerRow>>) {
        if self.bouncers == bouncers {
            return;
        }
        let behind = self.behind().map(str::to_owned);
        let clean = self.phase() == DraftPhase::Clean;
        self.bouncers = bouncers;
        let Some(bouncer) = behind else {
            return;
        };
        if matches!(self.origin, DraftOrigin::New { .. }) {
            if !self.bouncers.contains_key(&bouncer) {
                self.discard();
            }
            return;
        }
        match self.known_profile(&self.selected) {
            Some(profile) if clean => {
                let password = std::mem::take(&mut self.draft.password);
                self.draft = profile;
                self.draft.password = password;
            }
            Some(_) => {}
            None => self.leave_for_bouncer(&bouncer),
        }
    }

    /// Selects the bouncer in place of one of its networks, with the focus on its row.
    fn leave_for_bouncer(&mut self, bouncer: &str) {
        self.enter_saved(bouncer);
        self.settle();
        self.focus_request = Some(Stop::Network(bouncer.to_owned()));
    }

    /// Why Apply is refused for a bouncer's network. It needs a host. The nick is optional:
    /// the bouncer has one of its own.
    pub(super) fn bouncer_network_problem(&self) -> Option<Problem> {
        let sendable = |text: &str| !text.trim().contains(char::is_whitespace);
        if self.draft.host.trim().is_empty() {
            Some(Problem::MissingHost)
        } else if port_number(&self.draft.port) == 0 {
            Some(Problem::InvalidPort)
        } else if !sendable(&self.draft.nick) || !sendable(&self.draft.username) {
            Some(Problem::UnsendableIdentity)
        } else {
            None
        }
    }

    /// What Apply asks the bouncer for, or `None` when nothing was edited.
    pub fn bouncer_change(&self) -> Option<BouncerEdit> {
        let draft = self.draft.normalized();
        let wanted = BouncerNetwork {
            name: draft.name,
            host: draft.host,
            port: Some(port_number(&draft.port)),
            tls: Some(draft.tls),
            nickname: draft.nick,
            username: draft.username,
            realname: draft.realname,
            ..BouncerNetwork::default()
        };
        let password = self.secret_edit(Secret::Password);
        match self.bouncer_row(&self.selected) {
            Some((_, row)) => {
                let attributes = BouncerAttributes::between(Some(&row.network), &wanted, password);
                (!attributes.is_empty()).then(|| BouncerEdit::Change {
                    net_id: row.network.net_id.clone(),
                    attributes,
                })
            }
            None => {
                let password = password.filter(|password| !password.is_empty());
                Some(BouncerEdit::Add(BouncerAttributes::between(None, &wanted, password)))
            }
        }
    }

    /// Remove on a bouncer's network: the first press arms the button, and the second returns
    /// what to ask the bouncer for.
    pub fn remove_from_bouncer(&mut self) -> Option<BouncerEdit> {
        if !self.can_remove(&[]) {
            self.remove_armed = false;
            return None;
        }
        if !std::mem::replace(&mut self.remove_armed, true) {
            return None;
        }
        self.remove_armed = false;
        self.bouncer_row(&self.selected).map(|(_, row)| BouncerEdit::Delete {
            net_id: row.network.net_id.clone(),
        })
    }

    /// Records that the change was sent, which locks the form, or why it was not.
    pub fn note_bouncer_edit(&mut self, removing: bool, sent: Result<(), String>) {
        let Some(bouncer) = self.behind().map(str::to_owned) else {
            return;
        };
        self.settle();
        match sent {
            Ok(()) => self.bouncer_wait = Some(BouncerWait { bouncer, removing }),
            Err(reason) => self.bouncer_notice = reason,
        }
    }

    /// Takes the bouncer's answer: the changed network's id, or why nothing changed. An
    /// accepted Apply asks the sheet to close. An answer nothing waits for is dropped: the
    /// draft it was for was discarded.
    pub fn finish_bouncer_edit(&mut self, bouncer: &str, outcome: Result<String, String>) {
        let Some(wait) = self.bouncer_wait.take_if(|wait| wait.bouncer == bouncer) else {
            return;
        };
        match outcome {
            Err(reason) => self.bouncer_notice = reason,
            Ok(_) if wait.removing => self.leave_for_bouncer(bouncer),
            Ok(network_id) => {
                // The list can still be on its way, and then the bouncer is selected.
                let listed = self.bouncer_row(&network_id).is_some();
                self.enter_saved(if listed { &network_id } else { bouncer });
                self.settle();
                self.close_request = true;
            }
        }
    }

    /// Whether an accepted Apply asked the sheet to close, once.
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    pub fn bouncer_waiting(&self) -> bool {
        self.bouncer_wait.is_some()
    }

    /// Where the bouncer's connection to the selected network stands, or empty.
    pub fn bouncer_state(&self) -> String {
        match self.bouncer_row(&self.selected) {
            Some((bouncer, row)) if !row.state.is_empty() => {
                format!("{}: {}", self.bouncer_name(bouncer), row.state)
            }
            _ => String::new(),
        }
    }

    /// What became of the last change: it waits, or it failed. Empty for neither.
    pub fn bouncer_notice(&self) -> &str {
        if self.bouncer_wait.is_some() {
            WAITING_TEXT
        } else {
            &self.bouncer_notice
        }
    }

    /// A field's help text, which for a bouncer's network can differ.
    pub fn help(&self, field: ConnectField) -> Option<&'static str> {
        if field == ConnectField::ServerPassword && self.behind().is_some() {
            return Some(PASSWORD_HELP);
        }
        field.help()
    }

    fn bouncer_password_saved(&self) -> bool {
        self.bouncer_row(&self.selected)
            .is_some_and(|(_, row)| row.password_saved)
    }

    /// The credential sentence for a bouncer's network.
    pub(super) fn bouncer_password_status(&self) -> String {
        match (self.password_edited, self.draft.password.is_empty()) {
            (true, false) => "password changed; apply to save securely",
            (true, true) if self.bouncer_password_saved() => "password is forgotten once applied",
            (false, _) if self.bouncer_password_saved() => "password saved securely",
            _ => "",
        }
        .to_owned()
    }

    /// Drops the typed password. A saved one goes with the next Apply.
    pub(super) fn forget_bouncer_password(&mut self) {
        self.draft.password = SecretText::default();
        self.password_edited = self.bouncer_password_saved();
    }

    /// Whether the next Apply clears the password. Nothing else in the draft shows it.
    pub(super) fn forgets_bouncer_password(&self) -> bool {
        self.password_edited && self.draft.password.is_empty() && self.behind().is_some()
    }

    /// Whether the password can be forgotten: one is saved or typed, and it is not forgotten
    /// already. Unlike a saved network's, it goes on Apply, since the bouncer has it too.
    pub(super) fn can_forget_bouncer_password(&self) -> bool {
        let held = !self.draft.password.is_empty();
        self.bouncer_wait.is_none()
            && (held || (self.bouncer_password_saved() && !self.password_edited))
    }
}

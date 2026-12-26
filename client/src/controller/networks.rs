//! The sidebar's network order and collapse state.
//! `SetNetworkOrder`, `SetNetworkCollapsed`, `SetAllNetworksCollapsed`
//! `IsNetworkCollapsed` and `MoveNetwork` in `tui/internal/controller/controller.go`.
//! The order and the collapse set live on the controller, because the sidebar reads
//! the controller's order rather than the connection's. Each change is saved through the
//! preference store (`persistence.rs`), so the layout comes back on the next launch.

use std::collections::BTreeSet;

use crate::irc::viewnotify::{self, ViewNotify};
use crate::session::events::SessionState;
use crate::storage::credentialstore::{PURPOSE_NICKSERV, PURPOSE_PASSWORD};
use crate::storage::profilestore::Profile;
use crate::storage::settings::Status;

use super::bouncernetworks::is_child_id_of;
use super::controller::Controller;

impl Controller {
    /// The networks the controller knows, in id order: every registered session, and
    /// every network that has a recorded last error or a Status line. A network whose
    /// start was refused has no session, but Qt lists its profile in the sidebar, and
    /// its last error is the row's status line, so the row has to exist here.
    pub fn known_network_ids(&self) -> Vec<String> {
        let mut ids: BTreeSet<String> = self.manager.network_ids().into_iter().collect();
        ids.extend(self.last_errors.keys().filter(|id| !id.is_empty()).cloned());
        ids.extend(self.console.network_ids());
        ids.extend(self.profiles.keys().cloned());
        ids.extend(self.bouncers.values().flatten().map(|child| child.network_id.clone()));
        ids.into_iter().collect()
    }

    /// The network ids in display order (`NetworkOrder`): the recorded order first
    /// keeping only known networks (`known_network_ids`), then any other known network
    /// in id order. The networks behind a bouncer always follow it, in the bouncer's order.
    pub fn network_order(&self) -> Vec<String> {
        let known = self.known_network_ids();
        let mut seen = BTreeSet::new();
        let mut order = Vec::with_capacity(known.len());
        for id in &self.network_order {
            if seen.contains(id) || !known.contains(id) {
                continue;
            }
            seen.insert(id.clone());
            order.push(id.clone());
        }
        for id in known {
            if seen.insert(id.clone()) {
                order.push(id);
            }
        }
        self.with_bouncer_networks(order)
    }

    /// Records the sidebar order (`SetNetworkOrder`). An unchanged order does nothing. A
    /// network behind a bouncer has no place of its own to record.
    pub fn set_network_order(&mut self, order: &[String]) {
        let order: Vec<String> = order
            .iter()
            .filter(|id| self.bouncer_child(id).is_none())
            .cloned()
            .collect();
        if self.network_order == order {
            return;
        }
        self.network_order = order;
        self.persist_network_order();
        self.queue(vec![ViewNotify::Conversations]);
    }

    /// Whether a network's rows are folded in the sidebar (`IsNetworkCollapsed`).
    pub fn is_network_collapsed(&self, network_id: &str) -> bool {
        !network_id.is_empty() && self.network_collapsed.contains(network_id)
    }

    /// Folds or unfolds one network's rows (`SetNetworkCollapsed`).
    pub fn set_network_collapsed(&mut self, network_id: &str, collapsed: bool) {
        if network_id.is_empty() {
            return;
        }
        let changed = if collapsed {
            self.network_collapsed.insert(network_id.to_owned())
        } else {
            self.network_collapsed.remove(network_id)
        };
        if changed {
            self.persist_collapsed_networks();
            self.queue(vec![ViewNotify::Conversations]);
        }
    }

    /// Folds or unfolds every network at once (`SetAllNetworksCollapsed`).
    pub fn set_all_networks_collapsed(&mut self, collapsed: bool) {
        let order = self.network_order();
        let changed = order
            .iter()
            .any(|id| self.network_collapsed.contains(id) != collapsed);
        if !changed {
            return;
        }
        for id in order {
            if collapsed {
                self.network_collapsed.insert(id);
            } else {
                self.network_collapsed.remove(&id);
            }
        }
        self.persist_collapsed_networks();
        self.queue(vec![ViewNotify::Conversations]);
    }

    /// Forgets a network the Connect sheet removed (`ForgetNetwork`). A live session
    /// quits and stops; the network's conversations, Status log, last error, order
    /// collapse state and inbox rows go with it. The selection leaves it when it held
    /// the selection.
    ///
    /// Returns [`Status::Written`] when a known network was forgotten,
    /// [`Status::Absent`] when the id was empty or never known, and the real
    /// [`Status::AccessError`] / [`Status::FormatError`] from preflight or the
    /// combined settings write when that write is blocked — profile and secrets
    /// stay in place until that write succeeds. Connect Remove passes this into
    /// [`crate::model::connect::ConnectState::complete_remove`] so Apply and Remove
    /// share the same settings-file sentences.
    pub fn forget_network(&mut self, network_id: &str) -> Status {
        self.pump();
        if network_id.is_empty() {
            return Status::Absent;
        }
        let known = self.manager.find(network_id).is_some()
            || self.profiles.contains_key(network_id)
            || !self.console.lines(network_id).is_empty()
            || self
                .reducer
                .conversations()
                .keys()
                .any(|key| key.network_id == network_id);
        let had_profile = self.profiles.contains_key(network_id);
        let profile = self.profiles.get(network_id).cloned();
        if had_profile {
            let status = self.profile_store.preflight_remove(network_id);
            if matches!(status, Status::AccessError | Status::FormatError) {
                self.pump();
                return status;
            }
        }
        // Post-forget lists before any memory clear; the write must win first.
        let post_order: Vec<String> = self
            .network_order
            .iter()
            .filter(|id| *id != network_id)
            .cloned()
            .collect();
        let post_collapsed: Vec<String> = self
            .collapsed_network_ids()
            .into_iter()
            .filter(|id| id != network_id && !is_child_id_of(id, network_id))
            .collect();
        let persist_status =
            self.persist_forget_network(network_id, had_profile, &post_order, &post_collapsed);
        if matches!(
            persist_status,
            Status::AccessError | Status::FormatError
        ) {
            self.pump();
            return persist_status;
        }
        if let Some(session) = self.manager.find(network_id) {
            if session.state() == SessionState::Registered
                && self
                    .reducer
                    .server_features(network_id)
                    .monitor_advertised()
            {
                session.send_monitor('C', &[]);
                self.pump();
            }
        }
        if self.manager.is_live(network_id) {
            self.disconnect(network_id);
        }
        self.manager.discard(network_id);
        self.forget_bouncer_networks(network_id);
        self.autoaway_forget_network(network_id);
        self.read_marker_forget_network(network_id);
        self.monitor_forget_presence(network_id);
        self.forget_channel_list(network_id);
        self.scroll_places.forget(network_id);
        self.open_directs.forget(network_id);
        self.playback_times.borrow_mut().forget(network_id);
        self.playback.borrow_mut().drop_snapshot(network_id);
        self.closed.borrow_mut().forget(network_id);
        self.open_directs_motd_seen.remove(network_id);
        self.reducer.forget_network(network_id);
        self.cancelled_joins
            .retain(|key| key.network_id != network_id);
        self.console.forget(network_id);
        self.last_errors.remove(network_id);
        self.capabilities.remove(network_id);
        self.applied_profile_avatars.remove(network_id);
        self.current_nicks.remove(network_id);
        self.inbox.purge_network(network_id);
        self.network_order = post_order;
        self.network_collapsed.remove(network_id);
        if had_profile {
            self.finish_remove_profile(network_id, profile);
        }
        if self.console_network == network_id {
            self.console_network.clear();
            self.console_open = false;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|key| key.network_id == network_id)
        {
            self.selected = None;
            self.selected_target.clear();
        }
        self.queue(viewnotify::reset_all());
        self.queue(vec![ViewNotify::Status]);
        self.pump();
        if known {
            Status::Written
        } else {
            Status::Absent
        }
    }

    /// Collapsed network ids in sidebar display order, then the ones behind a saved bouncer
    /// that has not listed its networks yet, so a save before that keeps them folded.
    pub(super) fn collapsed_network_ids(&self) -> Vec<String> {
        let order = self.network_order();
        let unlisted = self.network_collapsed.iter().filter(|id| {
            !order.contains(id) && self.profiles.keys().any(|parent| is_child_id_of(id, parent))
        });
        order
            .iter()
            .filter(|id| self.network_collapsed.contains(*id))
            .chain(unlisted)
            .cloned()
            .collect()
    }

    /// One conf write for forget: drop the profile group when present and store
    /// the updated `networkOrder` / `collapsedNetworks` lists. Call before clearing
    /// controller state so a blocked Sync leaves profile and secrets in place.
    pub(super) fn persist_forget_network(
        &mut self,
        network_id: &str,
        remove_profile: bool,
        network_order: &[String],
        collapsed: &[String],
    ) -> Status {
        if self.backing.is_ephemeral() {
            return Status::Written;
        }
        self.preference_store
            .forget_network(network_id, remove_profile, network_order, collapsed)
    }

    /// In-memory profile and secret cleanup after the profile group is gone.
    pub(super) fn finish_remove_profile(&mut self, network_id: &str, profile: Option<Profile>) {
        self.applied_sessions.remove(network_id);
        if let Some(profile) = profile {
            self.queue_slot_removals(&profile, PURPOSE_PASSWORD);
            self.queue_slot_removals(&profile, PURPOSE_NICKSERV);
            self.delete_bouncer_passwords(&profile);
        }
        for key in self.credentials.pending().network(network_id) {
            self.delete_key(&key);
        }
        self.profiles.remove(network_id);
    }

    /// Moves a network `delta` places up (negative) or down (positive) in the
    /// sidebar (`MoveNetwork`). False when the network is unknown, the move is zero
    /// or it would leave the list.
    pub fn move_network(&mut self, network_id: &str, delta: isize) -> bool {
        if !self.is_movable_network(network_id) {
            return false;
        }
        let order = self.network_order();
        let movable_positions: Vec<usize> = order
            .iter()
            .enumerate()
            .filter(|(_, id)| self.is_movable_network(id))
            .map(|(index, _)| index)
            .collect();
        let movable: Vec<String> = movable_positions
            .iter()
            .map(|&index| order[index].clone())
            .collect();
        let Some(index) = movable.iter().position(|id| id == network_id) else {
            return false;
        };
        if delta == 0 {
            return false;
        }
        let Some(target) = index.checked_add_signed(delta) else {
            return false;
        };
        if target >= movable.len() {
            return false;
        }
        let mut tail = movable;
        let moved = tail.remove(index);
        tail.insert(target, moved);
        let mut new_order = order;
        for (slot, id) in movable_positions.into_iter().zip(tail) {
            new_order[slot] = id;
        }
        self.set_network_order(&new_order);
        true
    }

    fn is_stored_network(&self, network_id: &str) -> bool {
        !network_id.is_empty() && self.profiles.contains_key(network_id)
    }

    fn is_movable_network(&self, network_id: &str) -> bool {
        if self.bouncer_child(network_id).is_some() {
            return false;
        }
        if self.is_stored_network(network_id) {
            return true;
        }
        // Ephemeral shells (demo and unit tests) have no saved profiles; live
        // sessions may still reorder in memory without persisting draft ids.
        self.backing.is_ephemeral() && self.manager.find(network_id).is_some()
    }
}

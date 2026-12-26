//! The Connect sheet's side of a bouncer's networks: Apply and Remove ask the bouncer, and
//! its answer comes back through the notifications the shell drains.

use gpui::{Context, Window};

use crate::irc::bouncer::{BouncerEdit, BouncerNetwork};
use crate::irc::viewnotify::ViewNotify;
use crate::model::connect::BouncerRow;
use crate::ui::shell::Shell;

impl Shell {
    /// Hands the sheet what the bouncers list now.
    pub(super) fn sync_connect_bouncers(&mut self) {
        let row = |(network_id, network): (String, BouncerNetwork)| BouncerRow {
            state: self.controller.bouncer_network_state(&network_id),
            password_saved: self.controller.bouncer_password_saved(&network_id),
            network_id,
            network,
        };
        let lists = self
            .controller
            .bouncer_lists()
            .into_iter()
            .map(|(bouncer, networks)| (bouncer, networks.into_iter().map(row).collect()))
            .collect();
        self.connect.sync_bouncers(lists);
    }

    /// Gives the sheet the bouncers' lists when they changed, and then their answers, so an
    /// answer finds the network it is about.
    pub(super) fn drain_bouncer_answers(&mut self, surfaces: &[ViewNotify]) {
        let answers = self.controller.take_bouncer_answers();
        let listed = surfaces
            .iter()
            .any(|surface| matches!(surface, ViewNotify::Conversations | ViewNotify::Status));
        if listed || !answers.is_empty() {
            self.sync_connect_bouncers();
        }
        for answer in answers {
            self.connect.finish_bouncer_edit(&answer.bouncer, answer.outcome);
        }
    }

    /// Closes the sheet once the bouncer accepted an Apply, unless a sheet opened above it. A
    /// control that had focus can also leave with the bouncer's answer, and the card takes the
    /// focus then, so the keys still reach the sheet.
    pub(super) fn settle_connect_bouncers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let close = self.connect.take_close_request();
        if !self.connect_open || self.modal.is_some() {
            return;
        }
        if close {
            self.close_connect(window, cx);
        } else if self.connect_focused(window).is_none() && !self.connect_focus.is_focused(window) {
            window.focus(&self.connect_focus);
        }
    }

    pub(super) fn connect_apply_to_bouncer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.connect.problem().is_some() || self.connect.bouncer_waiting() {
            return;
        }
        match self.connect.bouncer_change() {
            Some(edit) => self.send_bouncer_edit(edit, false, cx),
            None => self.close_connect(window, cx),
        }
    }

    pub(super) fn connect_remove_from_bouncer(&mut self, cx: &mut Context<Self>) {
        match self.connect.remove_from_bouncer() {
            Some(edit) => self.send_bouncer_edit(edit, true, cx),
            None => cx.notify(),
        }
    }

    fn send_bouncer_edit(&mut self, edit: BouncerEdit, removing: bool, cx: &mut Context<Self>) {
        let Some(bouncer) = self.connect.behind().map(str::to_owned) else {
            return;
        };
        let sent = self.controller.edit_bouncer(&bouncer, edit);
        self.connect.note_bouncer_edit(removing, sent);
        self.drain_notifications(cx);
        cx.notify();
    }
}

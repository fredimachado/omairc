//! Where user scripts reach the window (`docs/scripting.md`): their entries in a right-click menu,
//! and their questions.

use std::rc::Rc;

use gpui::{prelude::*, px, App, Context, Entity, Pixels, Point, Window};

use crate::model::chords::Chord;
use crate::model::ConversationRef;
use crate::ui::sheets::script::{ScriptMenu, ScriptMenuEvent, ScriptQuestion, ScriptQuestionEvent};
use crate::ui::shell::modal::ActiveModal;
use crate::ui::shell::Shell;
use crate::ui::Handler;

/// A right click on a nick, or on a conversation, and where the pointer was.
pub type MenuHandler<T> = Handler<(T, Point<Pixels>)>;

impl Shell {
    /// Opens the menu scripts add to for `nick` in `target`, or for the channel itself. With no
    /// entries nothing opens.
    fn open_script_menu(
        &mut self,
        target: &ConversationRef,
        nick: Option<String>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() || self.connect_open {
            return;
        }
        let network_id = target.network_id.clone();
        let name = self.shown_name(target);
        let entries = self.controller.script_menu(&network_id, &name, nick.as_deref());
        if entries.is_empty() {
            return;
        }
        let menu = cx.new(|cx| ScriptMenu::new(entries, at, cx));
        let subscriptions = vec![cx.subscribe_in(
            &menu,
            window,
            move |shell: &mut Shell, _, event: &ScriptMenuEvent, window, cx| {
                shell.close_modal(window, cx);
                if let ScriptMenuEvent::Picked(entry) = event {
                    shell.controller.run_script_menu(entry, &network_id, &name, nick.as_deref());
                }
            },
        )];
        window.focus(&menu.read(cx).focus_handle());
        // Or the press goes on to focus the list it landed in.
        window.prevent_default();
        self.modal = Some(ActiveModal::ScriptMenu { menu, _subscriptions: subscriptions });
        cx.notify();
    }

    /// The conversation's name as the sidebar writes it. The reference holds it folded.
    fn shown_name(&self, target: &ConversationRef) -> String {
        let rows = self.controller.conversations();
        let row = rows.into_iter().find(|row| ConversationRef::from_key(&row.key) == *target);
        row.map_or_else(|| target.key.clone(), |row| row.target)
    }

    /// A right click on a sidebar row. A direct message has the menu of its nick.
    fn open_conversation_menu(
        &mut self,
        target: &ConversationRef,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.shown_name(target);
        let nick = (!self.controller.features(&target.network_id).is_channel(&name)).then_some(name);
        self.open_script_menu(target, nick, at, window, cx);
    }

    /// Shift+F10 and the menu key: the menu of the member under the cursor, or of the open
    /// conversation when the member list does not have the keys.
    pub fn open_menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chord_live(Chord::ScriptMenu, window, cx) {
            return;
        }
        let target = self.selected_ref();
        let member = self.member_focus.is_focused(window).then(|| self.current_member()).flatten();
        match member {
            Some(member) => {
                let row = self.members_scroll.bounds_for_item(self.member_cursor);
                let at = row.map_or_else(Point::default, |row| row.origin + self.members_scroll.offset());
                self.open_script_menu(&target, Some(member.nick), at, window, cx);
            }
            None => {
                let middle = window.viewport_size() / 2.;
                self.open_conversation_menu(&target, gpui::point(middle.width, px(72.)), window, cx);
            }
        }
    }

    /// Shows a waiting question once nothing else has the user's attention. A half-typed line
    /// keeps it back, so the next Enter does not answer it by accident.
    pub fn present_script_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.modal.is_some()
            || self.connect_open
            || self.find.is_some()
            || !self.composer.read(cx).text().is_empty();
        if busy || !self.controller.has_script_question() {
            return;
        }
        let Some(question) = self.controller.take_script_question() else { return };
        let sheet = cx.new(|cx| ScriptQuestion::new(&question, cx));
        let subscriptions = vec![
            cx.observe(&sheet, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &sheet,
                window,
                |shell: &mut Shell, _, event: &ScriptQuestionEvent, window, cx| {
                    if let ScriptQuestionEvent::Answered(text) = event {
                        if let Some(ActiveModal::ScriptQuestion { question, .. }) = &mut shell.modal {
                            if let Some(question) = question.take() {
                                shell.controller.answer_script_question(question, Some(text.clone()));
                            }
                        }
                    }
                    // Closing a question that is still open answers it with nothing.
                    shell.close_modal(window, cx);
                },
            ),
        ];
        window.focus(&sheet.read(cx).focus_handle(cx));
        self.modal = Some(ActiveModal::ScriptQuestion {
            sheet,
            question: Some(question),
            _subscriptions: subscriptions,
        });
        cx.notify();
    }
}

pub(super) fn member_menu_handler(entity: Entity<Shell>) -> MenuHandler<String> {
    Rc::new(move |(nick, at): (String, Point<Pixels>), window: &mut Window, cx: &mut App| {
        entity.update(cx, |shell, cx| {
            let target = shell.selected_ref();
            shell.open_script_menu(&target, Some(nick), at, window, cx);
        });
    })
}

pub(super) fn conversation_menu_handler(entity: Entity<Shell>) -> MenuHandler<ConversationRef> {
    Rc::new(move |(target, at): (ConversationRef, Point<Pixels>), window: &mut Window, cx: &mut App| {
        entity.update(cx, |shell, cx| shell.open_conversation_menu(&target, at, window, cx));
    })
}

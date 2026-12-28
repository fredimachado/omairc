//! What a user script shows (`docs/scripting.md`): the menu a right click opens, and a question.
//! Both name the script, so its words never pass for Omairc's own.

use std::rc::Rc;

use gpui::{
    actions, anchored, div, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle,
    Focusable, KeyBinding, MouseButton, Pixels, Point, Subscription, Window,
};

use crate::model::filter_list::step;
use crate::scripting::host::{MenuEntry, Question};
use crate::scripting::protocol::AskKind;
use crate::ui::input::SingleLineInput;
use crate::ui::key_bindings::{bind_return, RETURN_KEYS};
use crate::ui::sheets::frame::popup_frame;
use crate::util::{scaled_px, style, to_gpui, FONT_FAMILY};

actions!(script_sheets, [ScriptMenuUp, ScriptMenuDown, ScriptMenuPick, ScriptAnswer]);

pub fn bind_script_keys(cx: &mut App) {
    let mut bindings = vec![
        KeyBinding::new("up", ScriptMenuUp, Some("ScriptMenu")),
        KeyBinding::new("down", ScriptMenuDown, Some("ScriptMenu")),
    ];
    bindings.extend(bind_return(RETURN_KEYS, ScriptMenuPick, Some("ScriptMenu")));
    bindings.extend(bind_return(RETURN_KEYS, ScriptAnswer, Some("ScriptQuestion")));
    cx.bind_keys(bindings);
}

#[derive(Clone, Debug)]
pub enum ScriptMenuEvent {
    Picked(MenuEntry),
    /// A press outside the menu.
    Dismissed,
}

pub struct ScriptMenu {
    entries: Vec<MenuEntry>,
    selected: usize,
    at: Point<Pixels>,
    focus: FocusHandle,
}

impl EventEmitter<ScriptMenuEvent> for ScriptMenu {}

impl ScriptMenu {
    pub fn new(entries: Vec<MenuEntry>, at: Point<Pixels>, cx: &mut Context<Self>) -> Self {
        Self { entries, selected: 0, at, focus: cx.focus_handle() }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.selected = step(self.selected, self.entries.len(), delta);
        cx.notify();
    }

    fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.entries.get(index) {
            cx.emit(ScriptMenuEvent::Picked(entry.clone()));
        }
    }
}

impl Render for ScriptMenu {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app_style = style(cx);
        let hover = to_gpui(app_style.hover_color());
        let rows = self.entries.iter().enumerate().map(|(index, entry)| {
            div()
                .id(("script-menu", index))
                .h(scaled_px(&app_style, 28.))
                .px(scaled_px(&app_style, 10.))
                .rounded(scaled_px(&app_style, 5.))
                .flex()
                .items_center()
                .justify_between()
                .gap(scaled_px(&app_style, 24.))
                .cursor_pointer()
                .whitespace_nowrap()
                .when(index == self.selected, |this| this.bg(hover))
                .hover(move |s| s.bg(hover))
                .on_mouse_down(MouseButton::Left, cx.listener(move |menu, _, _, cx| menu.pick(index, cx)))
                .child(
                    div()
                        .text_size(scaled_px(&app_style, 12.))
                        .text_color(to_gpui(app_style.ink_color()))
                        .child(entry.label.clone()),
                )
                .child(
                    div()
                        .text_size(scaled_px(&app_style, 9.))
                        .text_color(to_gpui(app_style.muted_color()))
                        .child(entry.script.clone()),
                )
        });
        let card = div()
            .id("script-menu-card")
            .min_w(scaled_px(&app_style, 160.))
            .max_h(scaled_px(&app_style, 420.))
            .overflow_y_scroll()
            .p(scaled_px(&app_style, 4.))
            .bg(to_gpui(app_style.raised_color()))
            .border_1()
            .border_color(to_gpui(app_style.divider_color()))
            .rounded(scaled_px(&app_style, 7.))
            .font_family(FONT_FAMILY)
            .key_context("ScriptMenu")
            .track_focus(&self.focus)
            .on_action(cx.listener(|menu, _: &ScriptMenuUp, _, cx| menu.step(-1, cx)))
            .on_action(cx.listener(|menu, _: &ScriptMenuDown, _, cx| menu.step(1, cx)))
            .on_action(cx.listener(|menu, _: &ScriptMenuPick, _, cx| menu.pick(menu.selected, cx)))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .children(rows);
        div()
            .absolute()
            .size_full()
            .occlude()
            .on_any_mouse_down(cx.listener(|_, _, _, cx| cx.emit(ScriptMenuEvent::Dismissed)))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(anchored().position(self.at).snap_to_window_with_margin(px(8.)).child(card))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptQuestionEvent {
    /// Enter, with the text of the field if there is one.
    Answered(String),
    /// A press outside the card.
    Dismissed,
}

pub struct ScriptQuestion {
    script: String,
    text: String,
    field: Option<Entity<SingleLineInput>>,
    focus: FocusHandle,
    _redraw: Option<Subscription>,
}

impl EventEmitter<ScriptQuestionEvent> for ScriptQuestion {}

impl ScriptQuestion {
    pub fn new(question: &Question, cx: &mut Context<Self>) -> Self {
        let field = (question.kind == AskKind::Text)
            .then(|| cx.new(|cx| SingleLineInput::new("", "ScriptAnswerField", cx.focus_handle())));
        Self {
            script: question.script.clone(),
            text: question.text.clone(),
            _redraw: field.as_ref().map(|field| cx.observe(field, |_, _, cx| cx.notify())),
            field,
            focus: cx.focus_handle(),
        }
    }

    /// What takes the keys: the field, or the card when the question is yes or no.
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.as_ref().map_or_else(|| self.focus.clone(), |field| field.read(cx).focus_handle(cx))
    }

    fn answer(&mut self, cx: &mut Context<Self>) {
        let text = self.field.as_ref().map(|field| field.read(cx).text().to_owned()).unwrap_or_default();
        cx.emit(ScriptQuestionEvent::Answered(text));
    }
}

impl Render for ScriptQuestion {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app_style = style(cx);
        let muted = to_gpui(app_style.muted_color());
        let small = |text: String| div().text_size(scaled_px(&app_style, 11.)).text_color(muted).child(text);
        let hint = if self.field.is_some() {
            "Enter answers. Escape cancels. Never type a password here."
        } else {
            "Enter means yes. Escape means no."
        };
        let entity = cx.entity();
        let card = div()
            .w(scaled_px(&app_style, 380.))
            .p(scaled_px(&app_style, 16.))
            .bg(to_gpui(app_style.raised_color()))
            .border_1()
            .border_color(to_gpui(app_style.divider_color()))
            .rounded(scaled_px(&app_style, 9.))
            .flex()
            .flex_col()
            .gap(scaled_px(&app_style, 10.))
            .font_family(FONT_FAMILY)
            .key_context("ScriptQuestion")
            .track_focus(&self.focus)
            .on_action(cx.listener(|sheet, _: &ScriptAnswer, _, cx| sheet.answer(cx)))
            .child(small(format!("Your script \"{}\" asks", self.script)))
            .child(
                div()
                    .text_size(scaled_px(&app_style, 13.))
                    .text_color(to_gpui(app_style.ink_color()))
                    .child(self.text.clone()),
            )
            .when_some(self.field.clone(), |this, field| this.child(field))
            .child(small(hint.to_owned()));
        let dismiss = Rc::new(move |_: &mut Window, cx: &mut App| {
            entity.update(cx, |_, cx| cx.emit(ScriptQuestionEvent::Dismissed));
        });
        popup_frame(&app_style, card, move |window, cx| dismiss(window, cx))
    }
}

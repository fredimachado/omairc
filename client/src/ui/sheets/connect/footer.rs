//! The footer of the Connection tab (`client/src/ui/sheets/connect/` `connectionFooter`):
//! the selected network's name, then Remove, Discard, Disconnect and Apply. Apply is
//! accent when the draft is complete, and muted while `problem` says why it is not.
//! Remove is offered only when `can_remove` allows it, and its first press arms it.
//! Disconnect shows only while the selected network's session is live or reconnecting.

use gpui::{div, prelude::*, transparent_black, white, Div, FontWeight, MouseButton};

use crate::model::connect::{remove_label, Stop, APPLY_LABEL, DISCARD_LABEL, DISCONNECT_LABEL};
use crate::model::Style;
use crate::ui::sheets::connect::ConnectView;
use crate::util::{scaled_px, to_gpui, FONT_FAMILY};

/// The footer, 52px tall. The name is cut when the window is narrow.
pub fn render_footer(view: &ConnectView<'_>) -> impl IntoElement {
    let style = view.style;
    let name = view
        .state
        .rows()
        .into_iter()
        .find(|row| row.selected)
        .map(|row| row.label)
        .unwrap_or_default();
    let mut actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(scaled_px(style, 8.))
        .flex_shrink_0();
    if view.state.can_remove(view.populated) {
        actions = actions.child(remove_button(view, &name));
    }
    actions = actions.child(discard_button(view));
    if view.disconnectable {
        actions = actions.child(disconnect_button(view));
    }
    actions = actions.child(apply_button(view));

    div()
        .h(scaled_px(style, 52.))
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(scaled_px(style, 8.))
        .px(scaled_px(style, 18.))
        .child(
            div()
                .w(scaled_px(style, 6.))
                .h(scaled_px(style, 6.))
                .flex_shrink_0()
                .rounded(scaled_px(style, 3.))
                .bg(to_gpui(style.accent_color())),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(FONT_FAMILY)
                .text_size(scaled_px(style, 11.))
                .text_color(to_gpui(style.muted_color()))
                .child(name),
        )
        .child(actions)
}

/// A 30px button with a 7px radius, its label centred. Its handle and click come
/// from `stop`. The caller sets the fill, the border and the text.
fn base(view: &ConnectView<'_>, stop: Stop, width: f32) -> Div {
    let style = view.style;
    let mut button = div()
        .w(scaled_px(style, width))
        .h(scaled_px(style, 30.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(scaled_px(style, 7.))
        .border_1()
        .cursor_pointer()
        .font_family(FONT_FAMILY)
        .text_size(scaled_px(style, LABEL_SIZE))
        .on_mouse_down(MouseButton::Left, {
            let click = view.click(stop.clone());
            move |_, window, cx| click(window, cx)
        });
    if let Some(handle) = view.handle(&stop) {
        button = button.track_focus(handle);
    }
    button
}

/// The buttons' text size, and the inset of a label from each side of its button.
const LABEL_SIZE: f32 = 11.;
const LABEL_INSET: f32 = 8.;
/// The advance of one glyph in iA Writer Mono S, per point of size. The face is
/// monospaced, so a label's width is its character count times this.
const MONO_ADVANCE_EM: f32 = 0.6;
/// The armed Remove button grows to fit `Remove <name>?` between these widths.
const REMOVE_ARMED_MIN: f32 = 148.;
const REMOVE_ARMED_MAX: f32 = 240.;

/// How many characters fit in a label of a button `width` wide: its 1px border and the
/// insets come off, and every glyph has the same advance.
fn label_capacity(width: f32) -> usize {
    ((width - 2. - 2. * LABEL_INSET) / (LABEL_SIZE * MONO_ADVANCE_EM)).floor() as usize
}

/// The armed Remove button's width and text. It grows to fit `Remove <name>?`, up to
/// `REMOVE_ARMED_MAX`; past that the name is cut and ends in `…`, so the `?` still shows.
/// Widths are unscaled, as the font scales with them.
fn armed_remove(name: &str) -> (f32, String) {
    let full = remove_label(true, name);
    let length = full.chars().count();
    let needed = length as f32 * LABEL_SIZE * MONO_ADVANCE_EM + 2. + 2. * LABEL_INSET;
    let width = needed.ceil().clamp(REMOVE_ARMED_MIN, REMOVE_ARMED_MAX);
    let capacity = label_capacity(width);
    if length <= capacity {
        return (width, full);
    }
    let frame = remove_label(true, "").chars().count() + 1;
    let kept: String = name.chars().take(capacity.saturating_sub(frame)).collect();
    (width, remove_label(true, &format!("{}…", kept.trim_end())))
}

/// The label inside a button: centred, and cut with an ellipsis should it still run long.
fn label(style: &Style, text: impl Into<gpui::SharedString>) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .px(scaled_px(style, LABEL_INSET))
        .text_center()
        .truncate()
        .child(text.into())
}

/// `Remove`, or `Remove <name>?` once armed. Armed, the button widens to fit, up to a
/// limit past which the name ends in `…` (`armed_remove`).
fn remove_button(view: &ConnectView<'_>, name: &str) -> impl IntoElement {
    let style = view.style;
    let armed = view.state.remove_armed();
    let focused = view.is_focused(&Stop::Remove);
    let hover = to_gpui(style.hover_color());
    let (width, text) = if armed {
        armed_remove(name)
    } else {
        (88., remove_label(false, name))
    };
    base(view, Stop::Remove, width)
        .bg(if focused { hover } else { transparent_black() })
        .hover(move |s| s.bg(hover))
        .border_color(if focused {
            to_gpui(style.accent_color())
        } else {
            to_gpui(style.divider_color())
        })
        .text_color(to_gpui(style.accent_color()))
        .child(label(style, text))
}

/// `Discard`, which drops the draft's edits back to the saved network.
fn discard_button(view: &ConnectView<'_>) -> impl IntoElement {
    let style = view.style;
    let focused = view.is_focused(&Stop::Discard);
    let hover = to_gpui(style.hover_color());
    base(view, Stop::Discard, 88.)
        .bg(if focused { hover } else { transparent_black() })
        .hover(move |s| s.bg(hover))
        .border_color(if focused {
            to_gpui(style.accent_color())
        } else {
            to_gpui(style.divider_color())
        })
        .text_color(to_gpui(style.muted_color()))
        .child(label(style, DISCARD_LABEL))
}

/// `Disconnect`, shown while the selected network is live or reconnecting. It stops that
/// session and leaves the profile, so Apply starts the network again. Its press goes to
/// the shell, which asks the controller.
fn disconnect_button(view: &ConnectView<'_>) -> impl IntoElement {
    let style = view.style;
    let focused = view.is_focused(&Stop::Disconnect);
    let hover = to_gpui(style.hover_color());
    base(view, Stop::Disconnect, 108.)
        .bg(if focused { hover } else { transparent_black() })
        .hover(move |s| s.bg(hover))
        .border_color(if focused {
            to_gpui(style.accent_color())
        } else {
            to_gpui(style.divider_color())
        })
        .text_color(to_gpui(style.muted_color()))
        .child(label(style, DISCONNECT_LABEL))
}

/// `Apply`. Filled in accent when the draft can be applied. Otherwise it is raised
/// and muted, and a press does nothing. The problem line above says why.
fn apply_button(view: &ConnectView<'_>) -> impl IntoElement {
    let style = view.style;
    let ready = view.state.problem().is_none() && !view.state.bouncer_waiting();
    let focused = view.is_focused(&Stop::Apply);
    let ink = to_gpui(style.ink_color());
    let accent = to_gpui(style.accent_color());
    let border = match (focused, ready) {
        (false, _) => transparent_black(),
        (true, true) => ink,
        (true, false) => accent,
    };
    base(view, Stop::Apply, 88.)
        .bg(if ready {
            accent
        } else {
            to_gpui(style.raised_color())
        })
        .border_color(border)
        .font_weight(FontWeight::BOLD)
        .text_color(if ready {
            white()
        } else {
            to_gpui(style.muted_color())
        })
        .child(label(style, APPLY_LABEL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_armed_remove_button_fits_a_short_name() {
        let (width, text) = armed_remove("libera");
        assert_eq!(text, "Remove libera?");
        assert_eq!(
            width, REMOVE_ARMED_MIN,
            "a short name keeps the least width"
        );
        assert!(text.chars().count() <= label_capacity(width));
    }

    #[test]
    fn the_armed_remove_button_grows_for_a_longer_name() {
        let name = "irc.example.org · fred";
        let (width, text) = armed_remove(name);
        assert_eq!(text, format!("Remove {name}?"), "the whole name shows");
        assert!(width > REMOVE_ARMED_MIN && width <= REMOVE_ARMED_MAX);
        assert!(text.chars().count() <= label_capacity(width));
    }

    #[test]
    fn the_armed_remove_button_cuts_a_long_name_with_an_ellipsis() {
        let name = "PTnetsdsssssssssssssssssssssssssssssssssssssssssssssss";
        let (width, text) = armed_remove(name);
        assert_eq!(width, REMOVE_ARMED_MAX, "it grows no further");
        assert!(text.starts_with("Remove PTnet"), "{text}");
        assert!(
            text.ends_with("…?"),
            "the cut shows, and the question stays: {text}"
        );
        assert_eq!(
            text.chars().count(),
            label_capacity(width),
            "it fills the button"
        );
    }
}

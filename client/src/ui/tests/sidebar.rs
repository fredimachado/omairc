//! Sidebar layout and network header clicks.

use gpui::{div, prelude::*, px, Context, ScrollHandle, Window};

use crate::model::{theme::Theme, Style};
use crate::ui::sidebar::column::conversation_viewport;
use crate::ui::widgets::section_heading::channels_heading;

use super::fixture::{self, SeededShell, OMARCHY};

#[gpui::test]
fn the_list_does_not_size_the_rail_to_its_heading(cx: &mut gpui::TestAppContext) {
    // GPUI's test renderer ignores font runs. Disable horizontal stretch to expose
    // the intrinsic width that would truncate them before the rail sets its width.
    struct Rail(ScrollHandle);
    impl Render for Rail {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let style = Style::new(Theme::defaults_dark(), 1.);
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .child(conversation_viewport(&self.0, channels_heading(&style)))
        }
    }

    let scroll = ScrollHandle::new();
    cx.add_window_view(|_, _| Rail(scroll.clone()));
    assert_eq!(scroll.children_count(), 1);
    assert_eq!(scroll.bounds().size.width, px(0.));
}

#[gpui::test]
fn the_conversation_list_keeps_its_place_when_the_rail_reopens(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    ui.resize(fixture::WINDOW_WIDTH, 360.);
    let scroll = ui
        .shell
        .read_with(ui.cx, |shell, _| shell.sidebar_scroll.clone());
    scroll.scroll_to_bottom();
    ui.settle();
    let bounds = scroll.bounds();
    let offset = scroll.offset();
    assert!(offset.y < px(0.));
    assert_eq!(bounds.size.width, header(&mut ui).size.width);
    let list = scroll.bounds_for_item(0).expect("the network list");

    ui.keys("secondary-shift-s");
    // Style::scaled floors the collapsed rail at one pixel.
    assert!(scroll.bounds().size.width <= px(1.));
    assert_eq!(scroll.bounds().size.height, bounds.size.height);
    assert!(scroll.bounds_for_item(0).is_some());
    ui.keys("secondary-shift-s");
    assert_eq!(scroll.bounds(), bounds);
    assert_eq!(scroll.offset(), offset);
    assert_eq!(scroll.bounds_for_item(0), Some(list));
}

fn header(ui: &mut SeededShell<'_>) -> gpui::Bounds<gpui::Pixels> {
    let name: &'static str = Box::leak(format!("network-header-{OMARCHY}").into_boxed_str());
    ui.cx
        .debug_bounds(name)
        .expect("the omarchy header is drawn")
}

fn shows_status(ui: &SeededShell<'_>) -> bool {
    ui.shell
        .read_with(ui.cx, |shell, _| shell.status_network().is_some())
}

fn collapsed(ui: &SeededShell<'_>) -> bool {
    ui.shell.read_with(ui.cx, |shell, _| {
        shell.controller.is_network_collapsed(OMARCHY)
    })
}

#[gpui::test]
fn clicking_the_headers_background_opens_the_networks_status(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    ui.select("#omarchy");
    assert!(!shows_status(&ui));

    // Right of the name and status, left of `edit`: background the highlight lights up.
    let bounds = header(&mut ui);
    let x = f32::from(bounds.right()) - 60.;
    let y = f32::from(bounds.top()) + 6.;
    ui.click(x, y);
    assert!(
        shows_status(&ui),
        "the highlight opens Status, not only the name"
    );
    assert!(
        !collapsed(&ui),
        "a background click does not fold the network"
    );
}

#[gpui::test]
fn the_chevron_folds_the_network_without_opening_its_status(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    ui.select("#omarchy");

    // The chevron's hit area sits 12 in and 18 down, 14 x 28.
    let bounds = header(&mut ui);
    ui.click(
        f32::from(bounds.left()) + 19.,
        f32::from(bounds.top()) + 32.,
    );
    assert!(collapsed(&ui), "the chevron folds the network");
    assert!(!shows_status(&ui), "the chevron does not open Status");
}

#[gpui::test]
fn edit_opens_connect_without_opening_the_networks_status(cx: &mut gpui::TestAppContext) {
    let mut ui = fixture::open(cx);
    ui.select("#omarchy");

    // `edit` sits 10 in from the right edge and 18 down, 28 square.
    let bounds = header(&mut ui);
    ui.click(
        f32::from(bounds.right()) - 24.,
        f32::from(bounds.top()) + 32.,
    );
    assert!(ui.connect_open(), "edit opens Connect");
    assert!(!shows_status(&ui), "edit does not also open Status");
}

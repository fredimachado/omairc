//! The sidebar's network header: its whole highlight opens the network's Status, while
//! the chevron only folds the network.

use super::fixture::{self, SeededShell, OMARCHY};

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

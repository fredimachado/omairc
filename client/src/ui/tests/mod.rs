//! GPUI view tests for shell / transcript behaviour that only lived in QML.
//! The shared harness is [`fixture`]. Cutover mapping of every former QML UI
//! test case lives in `client/docs/qml-ui-test-checklist.md`.

mod drafts;
mod fixture;
mod layout;
mod multiline;
mod quit;
mod replies;
mod reader_position;
mod remove;
mod scroll_place;
mod scripts;
mod scroll_restore;
mod search;
mod sheets;
mod sidebar;
mod transcript;
mod typing;
mod wait_sends;
mod width_changes;

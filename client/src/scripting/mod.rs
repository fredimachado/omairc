//! User scripts (`docs/scripting.md`). Desktop only, with no Go twin.
//! `engine` is the interpreter and runs only in the `--script-host` child process. `host`
//! runs in the window and treats that child as hostile: `permission` decides what a script
//! may see and where it may send, and `protocol` is the JSON lines between the two.
//! Nothing here opens a socket or starts a process: `desktop::scriptprocess` launches the child.

pub mod engine;
pub mod host;
pub mod link;
pub mod permission;
pub mod protocol;
pub mod trial;

#[cfg(test)]
pub(crate) mod tests;

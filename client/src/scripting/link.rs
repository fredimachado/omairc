//! What the window needs from the system to run a script, and the pipes to a script's process.

use std::any::Any;
use std::io::{self, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use super::engine::read_line;
use super::protocol::{ToScript, MAX_LINE_BYTES};

/// A web reply's status and text, or why there is none.
pub type WebReply = Result<(u16, String), String>;

/// What the host needs from the system: a script's process, and a web request made for it.
pub trait Launcher {
    /// Whether `launch` can run `script` now without a long wait. The first call starts what it
    /// needs.
    fn ready(&self, _script: &str) -> bool {
        true
    }

    fn launch(&self, script: &str) -> io::Result<Link>;

    /// Asks `url`, which is on `host`, and never leaves that host. The reply comes later.
    fn web_get(&self, _url: &str, _host: &str) -> Receiver<WebReply> {
        mpsc::channel().1
    }
}

/// The two pipes to a script's process. Dropping it drops `guard`, which ends the process.
pub struct Link {
    to: Sender<String>,
    pub(super) from: Receiver<Vec<u8>>,
    _guard: Box<dyn Any>,
}

impl Link {
    /// Pipes run on their own threads, so a script that stops reading cannot block the window.
    pub fn over(
        output: impl Read + Send + 'static,
        mut input: impl Write + Send + 'static,
        guard: Box<dyn Any>,
    ) -> io::Result<Self> {
        let (to, lines) = mpsc::channel::<String>();
        thread::Builder::new().name("omairc-script-in".into()).spawn(move || {
            for line in lines {
                if input.write_all(line.as_bytes()).and_then(|()| input.flush()).is_err() {
                    return;
                }
            }
        })?;
        // One slot: a process that talks without being asked waits, and fills no memory here.
        let (answers, from) = mpsc::sync_channel(1);
        thread::Builder::new().name("omairc-script-out".into()).spawn(move || {
            let mut output = BufReader::new(output);
            while let Some(line) = read_line(&mut output) {
                if answers.send(line).is_err() {
                    return;
                }
            }
        })?;
        Ok(Self { to, from, _guard: guard })
    }

    /// False when the message is longer than the process reads. A closed pipe shows up in `from`.
    pub(super) fn tell(&self, message: &ToScript) -> bool {
        // The types are plain data, so writing them cannot fail.
        let mut line = serde_json::to_string(message).unwrap_or_default();
        line.push('\n');
        let fits = line.len() <= MAX_LINE_BYTES;
        if fits {
            let _ = self.to.send(line);
        }
        fits
    }
}

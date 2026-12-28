//! The web of a script's test: pages the test wrote, and no way to a real one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};

use serde::Deserialize;
use serde_json::Value;

use super::link::{Launcher, Link, WebReply};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Page {
    status: Option<u16>,
    /// Text, or any other JSON, which the script gets as text.
    body: Value,
    /// Makes the request fail with this reason.
    error: Option<String>,
}

/// Whether `text` is `pattern`, where each `*` stands for any text.
pub fn matches(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((before, rest)) => text.strip_prefix(before).is_some_and(|text| {
            text.char_indices().map(|(at, _)| at).chain([text.len()]).any(|at| matches(rest, &text[at..]))
        }),
    }
}

/// Starts scripts for real, and answers their web requests from the plan.
pub struct Offline {
    launcher: Box<dyn Launcher>,
    pages: BTreeMap<String, Page>,
    asked: Rc<RefCell<Vec<String>>>,
}

impl Offline {
    /// `asked` gets each address a script asks for.
    pub fn new(launcher: Box<dyn Launcher>, pages: BTreeMap<String, Page>, asked: Rc<RefCell<Vec<String>>>) -> Self {
        Self { launcher, pages, asked }
    }
}

impl Launcher for Offline {
    fn ready(&self, script: &str) -> bool {
        self.launcher.ready(script)
    }

    fn launch(&self, script: &str) -> io::Result<Link> {
        self.launcher.launch(script)
    }

    fn web_get(&self, url: &str, _host: &str) -> Receiver<WebReply> {
        self.asked.borrow_mut().push(url.to_owned());
        let page = self.pages.iter().find(|(address, _)| matches(address, url)).map(|(_, page)| page);
        let answer = match page {
            None => Err("the test has no page for this address".to_owned()),
            Some(Page { error: Some(error), .. }) => Err(error.clone()),
            Some(Page { status, body, .. }) => {
                let body = body.as_str().map_or_else(|| body.to_string(), str::to_owned);
                Ok((status.unwrap_or(200), body))
            }
        };
        let (reply, waiting) = mpsc::channel();
        let _ = reply.send(answer);
        waiting
    }
}

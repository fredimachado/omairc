//! `omairc script`: the guide to user scripts, and a test of one script. Neither talks to a
//! running window or to a network, so both work with the window open, closed or connected.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::controller::scripttrial::{self, Plan};
use crate::storage::paths;

use super::ipc;
use super::scriptprocess::ProcessLauncher;

/// The guide people read too. The rest of it is about how Omairc is built.
const GUIDE: &str = include_str!("../../../docs/scripting.md");
const GUIDE_END: &str = "## How it is contained";
const MAX_PLAN_BYTES: u64 = 4 * 1024 * 1024;

pub fn guide() -> String {
    let guide = GUIDE.split_once(GUIDE_END).map_or(GUIDE, |(guide, _)| guide);
    // The one link to another file of the repository.
    let guide = guide.replace("](scripts/README.md)", "](https://github.com/fredimachado/omairc/tree/main/docs/scripts)");
    format!("{}\n", guide.replace("\r\n", "\n").trim_end())
}

/// Tests the script in `file`, prints one JSON line, and returns the exit code: 0 when every step
/// went as expected. `steps` is a file, or `-` for stdin. With none, the script only loads.
pub fn test(file: &str, steps: Option<&str>, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let plan = match steps {
        None => Ok(Plan::default()),
        Some(steps) => read_plan(steps),
    };
    let report = plan.and_then(|plan| {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        scripttrial::run(Path::new(file), plan, Box::new(ProcessLauncher::for_trial(exe)), rest)
    });
    match report {
        Ok(mut report) => {
            report["scripts_folder"] = json!(paths::scripts_dir());
            let _ = writeln!(out, "{report}");
            i32::from(report["ok"] != true)
        }
        Err(problem) => {
            let _ = writeln!(out, "{}", ipc::error_response(&problem));
            let _ = writeln!(err, "{problem}");
            1
        }
    }
}

fn rest() {
    std::thread::sleep(Duration::from_millis(1));
}

fn read_plan(steps: &str) -> Result<Plan, String> {
    let mut text = String::new();
    let read = match steps {
        "-" => std::io::stdin().take(MAX_PLAN_BYTES).read_to_string(&mut text),
        file => std::fs::File::open(file).and_then(|file| file.take(MAX_PLAN_BYTES).read_to_string(&mut text)),
    };
    read.map_err(|error| format!("cannot read the steps in {steps}: {error}"))?;
    // PowerShell may put a byte order mark in front.
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|error| format!("cannot read the steps in {steps}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_is_for_writing_scripts() {
        let guide = guide();
        assert!(guide.contains("## Test a script") && guide.contains("## What a script can do"));
        assert!(!guide.contains(GUIDE_END) && !guide.contains('\r'));
        assert!(!guide.contains("](scripts/"), "a link that leads nowhere outside the repository");
    }
}

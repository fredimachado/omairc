//! The interpreter side: the loop a script's process runs. The window keeps a script's
//! variables and timers, so it can kill the process at any time.
//! QuickJS is C code with a history of memory bugs, so it runs only here, in the locked-down
//! process, and `Script::load` is the only place an interpreter is built.

use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::context::{intrinsic, EvalOptions};
use rquickjs::convert::Coerced;
use rquickjs::function::{Opt, Rest};
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Exception, Function, Runtime, Value as Js};
use serde_json::Value;

use crate::irc::listmask::expand_list_mask;

use super::protocol::{
    vars_fit, Action, AskKind, Deed, Fields, FromScript, SendKind, ToScript, MAX_ACTIONS,
    MAX_LINE_BYTES, MAX_TEXT_BYTES, MAX_VARS, MAX_VARS_BYTES, MAX_VAR_BYTES,
};

/// The most memory the interpreter hands out. The process has a higher limit of its own.
const MEMORY_BYTES: usize = 32 * 1024 * 1024;
/// How deep a script may recurse. It fits well inside the stack of the thread it runs on.
const STACK_BYTES: usize = 1024 * 1024;
/// How long one call may run. The window kills the process a second later.
const RUN_TIME: Duration = Duration::from_secs(1);
/// The largest whole number a JavaScript number holds exactly.
const MAX_WHOLE: f64 = 9_007_199_254_740_991.0;
/// The name a script has in its own stack traces.
const FILE: &str = "script.js";

/// The parts of JavaScript a script gets. Typed arrays, `Atomics`, proxies, weak references and
/// `performance` are left out: no script here needs them, and QuickJS bugs collect there.
type Parts = (
    intrinsic::Date,
    intrinsic::Eval,
    intrinsic::RegExpCompiler,
    intrinsic::RegExp,
    intrinsic::Json,
    intrinsic::MapSet,
    intrinsic::Promise,
);

/// Removes every way to turn text into code, so a chat line can never become a script. The two
/// `Error` settings go because setting either one leaks an object in QuickJS 0.18.
const REMOVE: &str = "
for (const f of [function () {}, function* () {}, async function () {}, async function* () {}]) {
    delete Object.getPrototypeOf(f).constructor;
}
delete globalThis.eval;
delete globalThis.Function;
delete Error.stackTraceLimit;
delete Error.prepareStackTrace;
";

/// What the running call has asked for so far.
#[derive(Default)]
struct Turn {
    network: String,
    target: String,
    actions: Vec<Action>,
    vars: Fields,
}

impl Turn {
    fn push(&mut self, action: Action) -> Result<(), String> {
        if let Some(problem) = action.problem() {
            return Err(problem.to_owned());
        }
        if self.actions.len() >= MAX_ACTIONS {
            return Err(format!("one call may do at most {MAX_ACTIONS} things"));
        }
        self.actions.push(action);
        Ok(())
    }

    fn at(&mut self, network: String, target: String, deed: Deed) -> Result<(), String> {
        self.push(Action::At { network, target, deed })
    }

    fn reply(&mut self, text: String) -> Result<(), String> {
        if self.target.is_empty() {
            return Err("reply has no conversation to answer here".to_owned());
        }
        self.at(self.network.clone(), self.target.clone(), Deed::Send { kind: SendKind::Say, text })
    }

    fn set_var(&mut self, name: String, value: Value) -> Result<(), String> {
        if name.len() > MAX_VAR_BYTES || value.as_str().is_some_and(|text| text.len() > MAX_VAR_BYTES) {
            return Err(format!("a variable holds at most {MAX_VAR_BYTES} bytes"));
        }
        if self.vars.len() >= MAX_VARS && !self.vars.contains_key(&name) {
            return Err(format!("a script keeps at most {MAX_VARS} variables"));
        }
        let before = self.vars.insert(name.clone(), value);
        if vars_fit(&self.vars) {
            return Ok(());
        }
        match before {
            Some(before) => self.vars.insert(name, before),
            None => self.vars.remove(&name),
        };
        Err(format!("a script keeps at most {} KB of variables", MAX_VARS_BYTES / 1024))
    }

    fn timer(&mut self, name: String, seconds: f64, function: String) -> Result<(), String> {
        // No timer waits 0 seconds, so this is refused like any other bad wait.
        self.push(Action::Timer { name, seconds: whole(seconds).unwrap_or(0), function })
    }
}

/// `text` on one line, cut to what one message holds.
fn short(text: &str) -> String {
    let mut line = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    if line.len() > MAX_TEXT_BYTES {
        line.truncate(line.floor_char_boundary(MAX_TEXT_BYTES - '…'.len_utf8()));
        line.push('…');
    }
    line
}

fn whole(number: f64) -> Option<i64> {
    (number.fract() == 0.0 && number.abs() <= MAX_WHOLE).then_some(number as i64)
}

fn random(low: f64, high: f64) -> Result<f64, String> {
    let (low, span) = whole(low)
        .zip(whole(high))
        .map(|(low, high)| (low, high - low + 1))
        .filter(|(_, span)| *span > 0)
        .ok_or("random needs a low whole number, then a high one")?;
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| "no random numbers are available")?;
    // The span is positive, so the remainder fits. The bias is far below anything visible.
    Ok((low + (u64::from_le_bytes(bytes) % span as u64) as i64) as f64)
}

/// The text, number, or true or false that `value` is.
fn to_json(value: &Js) -> Option<Value> {
    if let Some(number) = value.as_int() {
        Some(number.into())
    } else if let Some(flag) = value.as_bool() {
        Some(flag.into())
    } else if let Some(number) = value.as_float() {
        serde_json::Number::from_f64(number).map(Value::Number)
    } else {
        value.as_string()?.to_string().ok().map(Value::String)
    }
}

fn to_js<'js>(ctx: &Ctx<'js>, value: &impl serde::Serialize) -> rquickjs::Result<Js<'js>> {
    ctx.json_parse(serde_json::to_vec(value).unwrap_or_default())
}

/// Adds Omairc's calls, the only ones that reach outside the interpreter.
fn add_calls<'js>(ctx: &Ctx<'js>, turn: &Rc<RefCell<Turn>>) -> rquickjs::Result<()> {
    // A refusal becomes an exception in the script. The turn is never borrowed while script code
    // runs: arguments are converted before a call starts.
    fn checked<T>(ctx: &Ctx, result: Result<T, String>) -> rquickjs::Result<T> {
        result.map_err(|problem| Exception::throw_message(ctx, &problem))
    }
    type Text = Coerced<String>;
    let globals = ctx.globals();
    for (name, kind) in [("say", SendKind::Say), ("act", SendKind::Act), ("notice", SendKind::Notice)] {
        let turn = Rc::clone(turn);
        let send = move |ctx: Ctx<'js>, network: String, target: String, text: Text| {
            checked(&ctx, turn.borrow_mut().at(network, target, Deed::Send { kind, text: text.0 }))
        };
        globals.set(name, Function::new(ctx.clone(), send)?)?;
    }
    for name in ["echo", "print"] {
        let turn = Rc::clone(turn);
        let echo = move |ctx: Ctx<'js>, text: Text| checked(&ctx, turn.borrow_mut().push(Action::Echo { text: text.0 }));
        globals.set(name, Function::new(ctx.clone(), echo)?)?;
    }
    let shared = Rc::clone(turn);
    let reply = move |ctx: Ctx<'js>, text: Text| checked(&ctx, shared.borrow_mut().reply(text.0));
    globals.set("reply", Function::new(ctx.clone(), reply)?)?;

    let shared = Rc::clone(turn);
    let set_var = move |ctx: Ctx<'js>, name: String, value: Js<'js>| {
        if value.is_null() {
            shared.borrow_mut().vars.remove(&name);
            return Ok(());
        }
        let value = to_json(&value).ok_or_else(|| "a variable holds text, a number, or true or false".to_owned());
        checked(&ctx, value.and_then(|value| shared.borrow_mut().set_var(name, value)))
    };
    globals.set("set_var", Function::new(ctx.clone(), set_var)?)?;
    let shared = Rc::clone(turn);
    let get_var = move |ctx: Ctx<'js>, name: String, default: rquickjs::function::Opt<Js<'js>>| {
        let value = shared.borrow().vars.get(&name).cloned();
        match value {
            Some(value) => to_js(&ctx, &value),
            None => Ok(default.0.unwrap_or_else(|| Js::new_undefined(ctx))),
        }
    };
    globals.set("get_var", Function::new(ctx.clone(), get_var)?)?;

    let shared = Rc::clone(turn);
    let timer = move |ctx: Ctx<'js>, name: String, seconds: f64, function: String| {
        checked(&ctx, shared.borrow_mut().timer(name, seconds, function))
    };
    globals.set("timer", Function::new(ctx.clone(), timer)?)?;
    let shared = Rc::clone(turn);
    let stop_timer = move |ctx: Ctx<'js>, name: String| {
        checked(&ctx, shared.borrow_mut().push(Action::StopTimer { name }))
    };
    globals.set("stop_timer", Function::new(ctx.clone(), stop_timer)?)?;

    let shared = Rc::clone(turn);
    let kick = move |ctx: Ctx<'js>, network: String, channel: String, nick: String, reason: Opt<Text>| {
        let reason = reason.0.map(|reason| reason.0).unwrap_or_default();
        checked(&ctx, shared.borrow_mut().at(network, channel, Deed::Kick { nick, reason }))
    };
    globals.set("kick", Function::new(ctx.clone(), kick)?)?;
    let shared = Rc::clone(turn);
    let ban = move |ctx: Ctx<'js>, network: String, channel: String, who: String| {
        // An empty name would become a mask of its own.
        let params = if who.is_empty() { vec![who] } else { vec![expand_list_mask(&who)] };
        let deed = Deed::Mode { modes: "+b".to_owned(), params };
        checked(&ctx, shared.borrow_mut().at(network, channel, deed))
    };
    globals.set("ban", Function::new(ctx.clone(), ban)?)?;
    let shared = Rc::clone(turn);
    let mode = move |ctx: Ctx<'js>, network: String, channel: String, modes: String, params: Rest<Text>| {
        let params = params.0.into_iter().map(|param| param.0).collect();
        checked(&ctx, shared.borrow_mut().at(network, channel, Deed::Mode { modes, params }))
    };
    globals.set("mode", Function::new(ctx.clone(), mode)?)?;
    let shared = Rc::clone(turn);
    let topic = move |ctx: Ctx<'js>, network: String, channel: String, text: Text| {
        checked(&ctx, shared.borrow_mut().at(network, channel, Deed::Topic { text: text.0 }))
    };
    globals.set("topic", Function::new(ctx.clone(), topic)?)?;
    for (name, deed) in [("join", Deed::Join), ("part", Deed::Part)] {
        let turn = Rc::clone(turn);
        let go = move |ctx: Ctx<'js>, network: String, channel: String| {
            checked(&ctx, turn.borrow_mut().at(network, channel, deed.clone()))
        };
        globals.set(name, Function::new(ctx.clone(), go)?)?;
    }
    let shared = Rc::clone(turn);
    let members = move |ctx: Ctx<'js>, network: String, channel: String, function: String| {
        checked(&ctx, shared.borrow_mut().at(network, channel, Deed::Members { function }))
    };
    globals.set("members", Function::new(ctx.clone(), members)?)?;

    let shared = Rc::clone(turn);
    let web_get = move |ctx: Ctx<'js>, url: String, function: String| {
        checked(&ctx, shared.borrow_mut().push(Action::WebGet { url, function }))
    };
    globals.set("web_get", Function::new(ctx.clone(), web_get)?)?;
    for (name, kind) in [("ask", AskKind::Text), ("confirm", AskKind::Confirm)] {
        let turn = Rc::clone(turn);
        let question = move |ctx: Ctx<'js>, text: Text, function: String| {
            checked(&ctx, turn.borrow_mut().push(Action::Ask { kind, text: text.0, function }))
        };
        globals.set(name, Function::new(ctx.clone(), question)?)?;
    }
    globals.set("short", Function::new(ctx.clone(), |text: Text| short(&text.0))?)?;
    let roll = |ctx: Ctx<'js>, low: f64, high: f64| checked(&ctx, random(low, high));
    globals.set("random", Function::new(ctx.clone(), roll)?)
}

/// What went wrong, with the line of the script it happened on.
fn describe(error: CaughtError) -> String {
    match error {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            let stack = exception.stack().unwrap_or_default();
            let line: String = stack
                .split_once(&format!("{FILE}:"))
                .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
                .unwrap_or_default();
            if line.is_empty() { message } else { format!("{message} (line {line})") }
        }
        // QuickJS throws null when there is no room left for the error itself.
        CaughtError::Value(value) if value.is_null() => "out of memory".to_owned(),
        CaughtError::Value(value) => match to_json(&value) {
            Some(Value::String(text)) => text,
            Some(other) => other.to_string(),
            None => "it threw something that is not an error".to_owned(),
        },
        CaughtError::Error(error) => error.to_string(),
    }
}

/// One loaded script in an interpreter of its own.
struct Script {
    context: Context,
    turn: Rc<RefCell<Turn>>,
    started: Rc<Cell<Instant>>,
}

impl Script {
    /// Runs `source` once, which defines its functions, and names them.
    fn load(source: &str) -> Result<(Self, Vec<String>), String> {
        let runtime = Runtime::new().map_err(|error| error.to_string())?;
        runtime.set_memory_limit(MEMORY_BYTES);
        runtime.set_max_stack_size(STACK_BYTES);
        let started = Rc::new(Cell::new(Instant::now()));
        let clock = Rc::clone(&started);
        runtime.set_interrupt_handler(Some(Box::new(move || clock.get().elapsed() > RUN_TIME)));
        let context = Context::custom::<Parts>(&runtime).map_err(|error| error.to_string())?;
        let script = Self { context, turn: Rc::default(), started };

        let functions = script.run(|ctx| {
            ctx.eval::<(), _>(REMOVE)?;
            add_calls(ctx, &script.turn)?;
            let globals = ctx.globals();
            let ours: Vec<String> = globals.keys().collect::<rquickjs::Result<_>>()?;
            let mut options = EvalOptions::default();
            options.filename = Some(FILE.to_owned());
            ctx.eval_with_options::<Js, _>(source, options)?;
            let mut functions = Vec::new();
            for name in globals.keys::<String>() {
                let name = name?;
                if !ours.contains(&name) && globals.get::<_, Js>(&name)?.is_function() {
                    functions.push(name);
                }
            }
            Ok(functions)
        })?;
        if !functions.iter().any(|name| ["on_", "cmd_", "menu_"].iter().any(|start| name.starts_with(start))) {
            return Err("it has nothing to run. Write each handler as function on_text(e) { }".to_owned());
        }
        Ok((script, functions))
    }

    fn call(&self, function: &str, event: &Fields, vars: Fields) -> FromScript {
        let text = |name: &str| event.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        // What the script did while it loaded goes here too: nothing asked for then is carried out.
        *self.turn.borrow_mut() = Turn { network: text("network"), target: text("target"), actions: Vec::new(), vars };
        let outcome = self.run(|ctx| {
            let handler: Function = ctx.globals().get(function)?;
            let answer: Js = handler.call((to_js(ctx, event)?,))?;
            // An `async` handler has to finish within this call. Nothing it could wait for exists.
            match answer.as_promise() {
                Some(promise) => promise.finish::<Js>().map(drop),
                None => Ok(()),
            }
        });
        let turn = self.turn.take();
        FromScript::Done { actions: turn.actions, vars: turn.vars, error: outcome.err() }
    }

    /// Runs `body` against the clock.
    fn run<T>(&self, body: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<T>) -> Result<T, String> {
        self.started.set(Instant::now());
        let result = self.context.with(|ctx| body(&ctx).catch(&ctx).map_err(describe));
        if result.is_err() && self.started.get().elapsed() > RUN_TIME {
            return Err("it ran for more than a second".to_owned());
        }
        result
    }
}

/// Answers each line of `input` with one line on `output`, until either end closes or a line
/// makes no sense.
pub fn serve(input: impl Read, mut output: impl Write) {
    let mut script: Option<Script> = None;
    let mut input = BufReader::new(input);
    while let Some(line) = read_line(&mut input) {
        let Ok(message) = serde_json::from_slice::<ToScript>(&line) else {
            return;
        };
        let answer = match (message, &script) {
            (ToScript::Load { source }, _) => match Script::load(&source) {
                Ok((loaded, functions)) => {
                    script = Some(loaded);
                    FromScript::Loaded { functions }
                }
                Err(error) => FromScript::Refused { error },
            },
            (ToScript::Call { function, event, vars }, Some(script)) => script.call(&function, &event, vars),
            (ToScript::Call { .. }, None) => return,
        };
        let Ok(mut line) = serde_json::to_vec(&answer) else {
            return;
        };
        line.push(b'\n');
        if output.write_all(&line).and_then(|()| output.flush()).is_err() {
            return;
        }
    }
}

/// The next line without its newline, or `None` at the end or past `MAX_LINE_BYTES`.
pub(super) fn read_line(input: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    input.take(MAX_LINE_BYTES as u64).read_until(b'\n', &mut line).ok()?;
    (line.pop() == Some(b'\n')).then_some(line)
}

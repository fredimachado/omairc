# Scripting (proof of concept)

Desktop only. A script is a JavaScript text file, `<name>.js`, in the `scripts`
folder beside the settings file. There is no build step: Omairc interprets it, and
reloads it about a second after you save it. A new script does nothing until you allow it.

```js
// @read Libera/#my-channel
// @send Libera/#my-channel
// @send here

// Runs when somebody else speaks in a channel this script may read.
function on_text(e) {
    if (e.text === "!ping") reply(`pong, ${e.nick}`);
}

// Adds the command /dice.
function cmd_dice(e) {
    reply(`rolls a ${random(1, 6)}`);
}
```

More than thirty ready scripts are in [scripts/](scripts/README.md). To try them without a real network, point
the demo at a folder of scripts. It forgets what you allowed when it closes. You can allow any of
them, and [16 run at once](#how-many-scripts).

```powershell
$env:OMAIRC_SCRIPTS_DIR = "$PWD\docs\scripts"; cargo run --manifest-path client/Cargo.toml -- --demo-server
```

## Commands

| Command | What it does |
|---|---|
| `/script` | Lists the scripts, their state and what each may do |
| `/script allow <name>` | Shows what the script asks for. Typed again, allows exactly that |
| `/script stop <name>` | Stops the script, withdraws its approval and deletes its variables |
| `/script reload <name>` | Starts a stopped script again |
| `/script dangerously-allow-all` | Allows every script everything, for good. See [below](#allowing-everything) |
| `/script dangerously-allow-all off` | Goes back to asking |

There is no command that runs code from the composer or loads a script from a URL.

In a terminal, `omairc script guide` prints this guide, and `omairc script test` [tests a
script](#test-a-script) without a connection.

## Permissions

A script asks for access in comment lines at the top of the file.

| Line | Meaning |
|---|---|
| `// @read <network>/<channel or nick>` | Sees lines, joins, modes and the member list there |
| `// @read <network>/*` | Sees every channel on that network, plus nick changes, quits and `on_connect` |
| `// @read <network>/@direct` | Sees direct messages from people, never from services |
| `// @send <network>/<channel or nick>` | May send there |
| `// @send <network>/*` | May send to any channel on that network |
| `// @send <network>/@direct` | May send direct messages to people |
| `// @moderate <network>/<channel>` or `<network>/*` | May kick, ban, and set modes and the topic there |
| `// @join <network>/<channel>` or `<network>/*` | May join and leave there |
| `// @send here`, `// @moderate here`, `// @read here` | The same, in the conversation where you use its command or menu entry, for one minute. What the script asks for after that is refused, even if it began in time. `@read here` gives only the member list |
| `// @menu` | Adds entries to the right-click menus |
| `// @ask` | May ask you a question, only within a minute of you using its command or menu entry |
| `// @web <host>` | May send web requests to that one host |

`<network>` is the name in the sidebar, or the network's id. Channels never
include direct messages. If an edit asks for more than you allowed, the script
stops until you allow it again. An edit that asks for the same or less keeps
running.

A script that can read one place and send to another can copy text between them.
The approval text lists both, so check that the pair makes sense. The same goes for `@read`
with `@web`: a request can carry what the script has read to that site.

No permission includes another. A script that may moderate a channel cannot speak in it.
Kicks and modes work only if you have the rank for them. The server decides, as it does
when you type the command. A channel a script joins is joined again on the next start,
like one you join yourself.

### Allowing everything

`/script dangerously-allow-all` gives every script in the folder every permission, on every
network, and ignores what their headers ask for. Omairc shows a warning once. Type it again to
agree, and it never asks after that: scripts you add later and every edit run at once, also
after a restart.

Any file that lands in the folder can then read all your conversations, write to anybody in
your name and send what it reads to any web site, whoever put it there. Use it only when you
have read every script in the folder, and nobody else can write to it.

The sandbox and the limits stay. Scripts still have no files, no programs and no raw network,
cannot reach services such as NickServ or addresses on your own network, and can ask a
question only after you use them. `/script` starts with DANGER while this is on. `/script stop`
then stops a script only until you save it or open Omairc again, so move a script you do not
want out of the folder.

`/script dangerously-allow-all off` goes back to asking. A script you had allowed on its own
goes on with only that.

## What a script can do

Functions with these names are called. Write them as `function on_text(e) { }`, not as
`const on_text = ...`. Code outside a function runs once, when the script loads, and
nothing it sends or shows then goes anywhere. Your own variables last until the script
reloads. Use `set_var` for anything that must survive an edit or a restart. An edit also ends
the timers, web requests and questions of the copy before it. An answer you give after that
goes nowhere, and Status says so.

Every `e` has:

| Field | What it holds |
|---|---|
| `network` | The network's id. Pass it on to `say` and the other calls. It is not the name in the sidebar |
| `network_name` | The name in the sidebar |
| `target` | The channel, or the nick for a direct message. Empty for `on_quit`, `on_nick` and `on_connect` |
| `nick` | Who did it |
| `me` | `true` when `nick` is you. You join, leave and change modes too, so check it in `on_join` |
| `my_nick` | Your nick |
| `time` | The time in seconds since 1970 |

| Function | More fields of `e` |
|---|---|
| `on_text(e)`, `on_action(e)`, `on_notice(e)` | `text` |
| `on_join(e)` | |
| `on_part(e)`, `on_quit(e)` | `text`, the reason |
| `on_kick(e)` | `kicked`, `text` |
| `on_topic(e)` | `text` |
| `on_nick(e)` | `new_nick` |
| `on_connect(e)` | |
| `on_mode(e)` | `mode`, such as `+o`, and `text`, what it applies to. One call for each change. `text` is empty for a channel key |
| `cmd_<name>(e)` | `args`. Adds `/<name>` |
| `menu_nick_<label>(e)` | `nick` is the one you clicked. `menu_nick_give_voice` shows as "Give voice" |
| `menu_channel_<label>(e)` | |

In a channel, `e` also has `rank` (the nick's symbol, such as `@` or `+`), `op` (true when the
nick has ops or higher) and `my_op` (the same for you). A direct message has none of these, so
`e.op === undefined` tells the two apart.

`on_connect` comes once for each time a network connects. A script you allowed that has not
started yet gets it when it starts, if the network is still connected. A script you allow, edit
or reload while the network is connected does not get it until the next time.

Right-click a nick in the member list, or a row in the sidebar. `Shift+F10` or the menu key
opens the same menu for the member under the cursor, or for the open conversation. Nothing
opens when no script adds an entry.

| Call | Effect |
|---|---|
| `say(network, target, text)` | Sends a message. A leading `/` is sent as text |
| `act(network, target, text)` | Sends a `/me` line |
| `notice(network, target, text)` | Sends a notice |
| `reply(text)` | `say` to where the event came from |
| `echo(text)` or `print(text)` | Shows a line only you see, marked with the script's name. It goes where the event or command happened, or in Status when that was no conversation |
| `short(text)` | Gives `text` on one line, cut to what one message holds |
| `set_var(name, value)`, `get_var(name, default)` | Keeps text, numbers and true/false. `set_var(name, null)` deletes one |
| `kick(network, channel, nick, reason)` | Kicks. The reason is optional |
| `ban(network, channel, who)` | Bans a nick (`nick!*@*`) or a mask |
| `mode(network, channel, "+ov", nick, nick)` | Sets modes. `mode(network, channel, "-b", mask)` lifts a ban |
| `topic(network, channel, text)` | Sets the topic |
| `join(network, channel)`, `part(network, channel)` | Joins or leaves. It does not switch you there |
| `members(network, channel, function)` | Calls `function(e)` with `e.members`, a list of `{ nick, rank, op }` in the order of the panel, and `e.count` |
| `ask(text, function)` | Shows a question with a field. Calls `function(e)` with `e.answer`, or `null` if you close it |
| `confirm(text, function)` | Shows a yes or no question. `e.answer` is `true` or `false` |
| `web_get(url, function)` | Gets a page. Calls `function(e)` with `e.status`, `e.body` (text) and `e.error` |
| `timer(name, seconds, function)`, `stop_timer(name)` | Calls a function once, later. `e` has the fields of the call that set the timer, but `here` permissions end |
| `random(low, high)` | A whole number, both ends included |

`function` is the name of one of the script's functions, in quotes. The calls that take one
return at once, and the result comes in a later call. That call has the fields of the first
event too, so `e.nick`, `e.args` and `reply` still work in it. Your answer to a question starts a new
minute for `here` and `@ask`.

```js
// @web wttr.in
// @send here
function cmd_weather(e) {
    web_get(`https://wttr.in/${encodeURIComponent(e.args)}?format=3`, "got");
}
function got(e) {
    if (e.status === 200) reply(e.body.trim());
}
```

`web_get` is a plain HTTPS GET with no cookies. It follows a redirect only on the same host,
refuses addresses on your own network, and gives up after 10 seconds or 64 KB.

Variables are kept in `script-vars/<name>.json` in the state folder, as plain text, so keep
no secrets in them. A script may keep 100, and 64 KB in all.

The JavaScript is modern (classes, `Map`, `RegExp`, `Date`, `JSON`, `async`), but it is not
a browser or Node. There is no `require`, `import`, `fetch`, `setTimeout` or `process`.
`eval` and `new Function` are gone, so text from chat cannot become code. Typed arrays,
`Atomics`, `Proxy` and `WeakRef` are gone too. A call may run for one second.

### How many scripts

Omairc reads up to 200 scripts in the folder and runs up to 16 at once, because each running
script has a process of its own. An allowed script over the 16 waits, and starts when another
one stops. `/script` and Status say so.

### Next to mIRC

| mIRC | Here |
|---|---|
| Aliases | `cmd_<name>` |
| `on TEXT`, `JOIN`, `PART`, `KICK`, `NICK`, `QUIT`, `TOPIC`, `CONNECT` | `on_<event>` |
| `on OP`, `DEOP`, `VOICE`, `BAN`, `MODE` | `on_mode` |
| `$nick(#,n)`, `isop` | `members`, `e.op` |
| `%variables` | `set_var`, `get_var` |
| `/timer` | `timer` |
| `/echo`, `/msg`, `/describe`, `/notice` | `echo`, `say`, `act`, `notice` |
| `/kick`, `/ban`, `/mode`, `/topic`, `/join`, `/part` | The same names |
| Popups | `menu_nick_<label>`, `menu_channel_<label>`. No submenus |
| `$input`, `$?` | `ask`, `confirm` |
| Sockets, for web lookups | `web_get`, one host per permission |
| Custom dialogs and windows, `@windows`, sounds | Not in this version |
| `on INPUT` | Left out. It would see passwords typed as `/ns identify` |
| Files, raw sockets, `/run`, `/dll`, `$eval`, `$decode` | Left out on purpose |

## Test a script

`omairc script test` runs a script on its own, against a pretend network inside that one
command. It uses the real interpreter, sandbox and permission checks. It cannot reach a server,
a web site, your settings or a running Omairc, so it is safe while Omairc is open and
connected. Keep a script outside the scripts folder until it works.

```sh
omairc script test dice.js              # only loads it
omairc script test dice.js steps.json   # runs the steps
omairc script test dice.js - < steps.json
```

```json
{
  "steps": [
    { "server": ":bob!b@host PRIVMSG #my-channel :!ping",
      "expect": { "sent": ["Libera PRIVMSG #my-channel :pong, bob"] } },
    { "type": "/dice",
      "expect": { "sent": ["Libera PRIVMSG #my-channel :rolls a *"] } }
  ]
}
```

The pretend world has the networks and channels the header names, so the script needs no
change. A network with no channel named gets `#test`. A header with no network gets the network
`test`. Your nick is `me`. Every channel has `@me`, `@ann`, `bob` and `+cat`. The permissions
in the header count as agreed to, and nothing else is allowed.

Each step does one of these:

| Step | What happens |
|---|---|
| `"server": "<line>"` | The server sends this raw IRC line. Use it for messages, joins, kicks, modes and the rest. `:bob!b@host PRIVMSG me :hi` is a direct message |
| `"type": "<text>"` | You type this in the composer, such as `/dice`. A line the composer refuses, such as a command that does not exist, fails the step |
| `"menu": "<label>"` | You pick this right-click entry. Add `"nick": "bob"` for the menu of a nick, who must be in the channel then. Without it, it is the menu of the channel, or in a direct message the menu of its nick |
| `"answer": <value>` | You answer the question the script asked: text or `true`, or `null` to close it. Until then `type` and `menu` fail, because the question covers the window |
| `"wait": <seconds>` | Time skips ahead, and the timers due by then run, up to 1000. Between waits, timers, limits and `e.time` stand still. `Date` always has the real time |

`"network"` and `"in"` (a channel or nick) say where. Without them it is the first network, and
its first channel. Type `/join #other` for one more channel. A `server` line that makes no
sense does nothing, as in the window. A menu label must match in full, capitals too.

The pretend server answers a join, a part, a topic, a nick change and your own messages. It does
not answer a kick or a mode, so the member list stays as it was. Send its line in the next step
if the script needs it, such as `:me!u@host MODE #test +b bad!*@*`.

A script gets web pages only from the test. `*` in an address stands for any text:

```json
{ "web": { "https://api.example.com/rate?*": { "status": 200, "body": { "rate": 1.1 } },
           "https://down.example.com/*": { "error": "timed out" } },
  "steps": [ { "type": "/rate usd" } ] }
```

In PowerShell, pipe the output on, for example to `Out-String` or `ConvertFrom-Json`. Without a
pipe PowerShell does not wait for it.

The command prints one line of JSON and exits with 0 if `ok` is true. `may` is what the header
asks for, `functions` is what Omairc will call, and `world` is the pretend world. `steps` has
one entry for loading and connecting, step 0, and one for each step:

| Field | What it holds |
|---|---|
| `sent` | Each message, notice, join, part, kick, mode, topic and nick change that went to a server, by the script or by what you typed, as `<network> <line>`. All networks are in one list, in the order they were sent. Connecting and other lines of Omairc's own are left out |
| `shown` | Each line only you see, as `<network>/<channel, nick or Status> <text>`. The channel or nick is in lower case. `echo` lines start with `[<script>]` |
| `errors` | What the script did wrong: a JavaScript error, something it may not do, or a limit it hit |
| `web` | The addresses it asked for |
| `question` | The question waiting for an answer, or `null` |
| `failed` | Why the step failed, or `null` |

`expect` may have `sent`, `shown`, `errors`, `web` and `question`. A list must match in full and
in order, and `*` stands for any text. A list you leave out is not checked, except `errors`: an
error you did not expect always fails the step. `"question": null` means that no question may wait. So start with no `expect`, read what happened,
then write down what should happen.

The send limit is real: five lines at once, then one every two seconds. More are lost, not
sent later, and `errors` says so. Put a `wait` between steps that send a lot. `set_var` works, and lasts until the command ends. Type
`/script reload <name>` as a step to check that a script finds its variables again.

To use a script, copy it to the scripts folder. The output names that folder as
`scripts_folder`. Then the user types `/script allow <name>` in Omairc, twice. If they have
turned on `/script dangerously-allow-all`, it runs as soon as it is in the folder.

## How it is contained

```
 omairc window                             omairc --script-host (one per script)
 +----------------------------+            +------------------------------+
 | IRC, passwords, settings   |  event     | operating system limits      |
 |   |                        | ---------> |   +------------------------+ |
 |   v                        |            |   | QuickJS, with no file, | |
 | permission check on events |  actions   |   | network or process API | |
 | permission check on it all | <--------- |   +------------------------+ |
 | rate limit, size checks    |            |                              |
 +----------------------------+            +------------------------------+
```

1. **The language has nothing to abuse.** QuickJS knows nothing of files, sockets or
   processes, and Omairc adds only the calls listed above. Run time (1 second), memory
   (32 MB) and recursion are capped.
2. **Each script has its own process.** A crash, a stack overflow or an endless
   loop ends that process, never the window. Omairc kills a script that takes
   longer than two seconds to answer. The process gets none of your environment
   variables.
3. **The operating system limits that process.** See the table below. If the
   limits cannot be applied, the script does not start.
4. **The window trusts nothing the process says.** Every answer is parsed with
   size limits, and everything it asks for is checked against the approval in the
   window process. A script that broke out of QuickJS still could not send, kick or
   join where you did not allow it. Web requests are made by the window too, so the
   script's process never needs a network.

| | Windows | Linux | macOS |
|---|---|---|---|
| Start programs | blocked | blocked | blocked |
| Write, empty or delete files | blocked | blocked | blocked |
| Read your files | blocked | blocked | blocked |
| Change file permissions | blocked | blocked | blocked |
| Open sockets | blocked | blocked | blocked |
| Memory | 128 MB | 128 MB | 128 MB, checked ten times a second |

On Windows each script's process starts inside its own AppContainer, the less privileged
kind, with no capabilities, and inside a job that allows one process. It inherits only its
two pipes. If the process finds it is not in a container, it exits. From inside, it also
cannot reach the pipe the `omairc` command uses, or the memory of the window or of another
script. It can still read the parts of `C:\Windows` that every program may read.

Windows can take a while to create the first container (once it took over a minute here,
then about 10 ms each). Omairc does that on a thread, after you allow a script, and
`/script` says so while the script waits. For each script Windows keeps a registry entry
and an empty folder, `%LOCALAPPDATA%\Packages\omairc.script.<name>`.

`client/tests/script_sandbox.rs` tries each of these with and without the limits.
CI runs it on all three systems.

On Linux, Landlock takes away every file, which needs kernel 6.2 or later, and a seccomp filter
refuses every system call but the 24 that the interpreter needs. If either cannot be set, no
script starts. On macOS the system's own sandbox does it.

macOS has no memory limit that works for this, so there Omairc measures each script's
process ten times a second and ends it above 128 MB. Between two checks it can go over. If Omairc
itself crashes, nothing measures a script that broke out.

These OS limits matter only if QuickJS itself has a hole, because scripts have no call
that touches files or sockets. QuickJS is C code, and holes have been found in it, so
they are not optional.

Omairc never gives a script passwords, SASL data, raw server lines, lines from
services such as NickServ, your own messages, channel keys, or replayed history. A script
cannot message a service. It may send five lines at once, then one every two seconds, and
the rest are dropped. Kicks, modes, topics, joins and parts count as lines. Web requests
have their own limit, five and then one every five seconds.

A question names the script that asks it and tells you not to type a password. It waits
until your composer is empty, so an Enter meant for a message does not answer it. The
labels in a menu are plain letters and digits, with the script's name beside them.

## Why QuickJS

| Option | Why not, or why |
|---|---|
| QuickJS (`rquickjs`) | A language people know, small, and it has limits on time, memory and recursion. It is C, so memory bugs are possible |
| Rhai | The first version of this used it. Rust, so no C memory bugs, but its own language |
| Boa | JavaScript in Rust, but no memory limit, and about ten times the size |
| Luau (`mlua`) | Built for untrusted code, but adds a C++ engine. Its own docs say the sandbox is not formally proven |
| C#, WebAssembly | Scripts would be compiled |

What checking QuickJS 0.18 turned up:

- The project published ten
  [security advisories](https://github.com/quickjs-ng/quickjs/security) between May and
  July 2026, one of them critical. All are for versions before 0.18. New ones will come,
  so this dependency needs updating promptly.
- Several were in typed arrays, `Atomics` and `Proxy`, which is why Omairc leaves those out.
- Deleting the global `eval` is not enough. `(function () {}).constructor("...")` compiles
  text too, and so do three other constructors. Omairc removes all of them.
- Setting `Error.stackTraceLimit` or `Error.prepareStackTrace` leaks an object, and QuickJS
  then aborts when it closes. Omairc removes both. A test calls each remaining builtin with
  odd arguments to catch the next one.

## Before this ships

- Windows: delete a script's container when the script goes, and all of them on uninstall.
- Complete script commands in the slash popup.
- Decide whether the TUI gets it. That needs a JavaScript interpreter for Go.

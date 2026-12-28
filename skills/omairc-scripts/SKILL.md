---
name: omairc-scripts
description: >-
  Writes, explains, fixes and tests user scripts for the Omairc desktop IRC
  client: auto-replies, slash commands, right-click entries, channel moderation,
  timers and web lookups in JavaScript. Tests run offline, with no IRC
  connection, also while Omairc is open. Use when the user wants an Omairc
  script, plugin, bot or alias, something like a mIRC script, or asks what
  Omairc scripts can do.
---

# Omairc scripts

A script is one JavaScript file. Omairc interprets it in a sandbox, and the
user approves what its header asks for.

## 1. Read the guide

```sh
omairc script guide
```

It names every event, call, permission and limit, and the format of a test. It
matches the installed version, so trust it over memory. The language is not
Node or a browser: there is no `require`, `fetch` or `setTimeout`. If something
is not in the guide, a script cannot do it. Say so instead of guessing.

If `omairc` does not know `script`, the installed version is too old.

Ready scripts to start from:
https://github.com/fredimachado/omairc/tree/main/docs/scripts

## 2. Write it outside the scripts folder

Work in a temporary or project folder. A file in the scripts folder is live: a
script the user allowed before reloads when it is saved, and with
`/script dangerously-allow-all` any new file runs at once on their real
networks.

Ask for the least the script needs. `// @send here` is enough for a command
that answers where it is typed. The user needs to tell you the network's name,
as the sidebar shows it, and the channel. `omairc connections` lists the names
if Omairc is running.

## 3. Test it

```sh
omairc script test dice.js steps.json
```

Needs no window and no connection, and never uses one. It prints one JSON line.

1. Run it with no steps. `ok` must be true, and `functions` must list each
   function you meant Omairc to call.
2. Add steps with no `expect`, and read `sent`, `shown` and `errors`.
3. Add `expect` for what should happen, and steps for what should not: a line
   the script must ignore, a wrong argument, a web page that fails.

Never test through the running client. Do not use `omairc send`, do not connect
to a server, and do not type to real people to see if a script works.

## 4. Hand it over

Tell the user what the script does and what it asks for (`may` in the output).
Copy it to `scripts_folder` only if they want it installed. They then type
`/script allow <name>` in Omairc, twice. Only the user approves a script: do not
type that for them, and never suggest `/script dangerously-allow-all` as a way
around a permission error.

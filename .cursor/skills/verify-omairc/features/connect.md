# Connect

Connect is the first-run sheet that asks for a network profile before the compiled window can show a live conversation.

## Sub-features

- `connect-first-run` shows the Connect overlay when no complete profile is saved.
- `connect-defaults` prefills Name `chat.freenode.net`, Host `chat.freenode.net`, Port `6697`, TLS on, and Autojoin `#omarchy`.
- `connect-on-startup` offers an opt-in `Connect automatically on startup` toggle, off by default.
- `connect-preferences` holds global settings. `Reopen direct messages on startup` is on by default and takes effect immediately, without Apply. `Open conversations at unread` is on by default. `Show mIRC colors` is on by default on desktop and TUI, takes effect at once for lines already on screen (mIRC FG/BG paint; bold/italic/underline stay when off), and is also `/pref colors` against the shared `showIrcColors` key. `Color palette` cycles classic ↔ vivid (classic by default), takes effect at once for nick and network icon hues, and is also `/pref palette`. `/pref` reads and sets these from the composer. `/pref joins` chooses folded, every, or hidden for join, part, quit, and nick lines. Folded is the ordinary case. Enter on those controls walks focus; Space (not Enter) flips the Show mIRC colors switch; Ctrl+Enter applies the selected network from this tab as well.
- `connect-bouncer-login` offers `Account` and `Bouncer network` above the passwords, in both clients. Both start empty. SASL logs in as Account, or the nick when it is empty, and appends `/network` when Bouncer network is set. A space or a slash in either names the problem and keeps Apply muted. The desktop fields have `?` help marks.
- `connect-bouncer-networks` lists every network behind a soju login when Bouncer network is empty, in both clients. Each gets its own connection and its own sidebar section directly under the bouncer, in the bouncer's order; only the bouncer moves. A network the bouncer cannot reach shows the bouncer's error, `Connecting` or `Offline` under its name. `edit` or `Ctrl+,` on such a network opens its own row in the rail. Disconnect and Remove on the bouncer take its networks along. Proof needs a soju server, or a script that speaks its lines; no recipe drives it.
- `connect-bouncer-edit` adds, changes and removes a soju bouncer's networks, in both clients. The rail lists them indented under the bouncer, then `+ Add to <bouncer>`, which like `+ Add network` shows only while the draft is unchanged. Such a network has Name, Host, Port, TLS, Nick, Username, Real name and Server password, in that order, and a line with the bouncer's state for it. It has no Autojoin, startup switch, Account, Bouncer network, NickServ password or Disconnect. Only Host is required. Apply sends what changed, shows `Waiting for the bouncer` and locks the sheet. Acceptance closes the sheet; a refusal, 45 seconds of silence or a lost connection keeps the draft and says why. A bouncer that is not connected answers `Connect to the bouncer to change its networks`. Remove takes two presses here, then selects the bouncer and leaves the sheet open. The server password is stored once the bouncer accepts it and is deleted with its network, with the bouncer, or when the bouncer's login changes. It never shows in Status. Proof needs what `connect-bouncer-networks` needs.
- `connect-nick-required` shows `Nick is required` and keeps Apply muted while Nick is empty.
- `connect-required` keeps the sheet up on first run; Escape and an outside click do not dismiss it.
- `connect-modal` covers the whole window with a 50% transparent dimmer. Sidebar servers, conversations, and channel members stay visible but cannot be clicked or walked while Connect is open. After a profile exists, a click on that dimmer still dismisses the sheet without changing the selected conversation.
- `connect-keyboard` tabs from the network list through the form to Apply, and Shift+Tab returns. Enter walks the next field. Ctrl+Enter Applies the selected network from any focus, including Preferences. Ctrl+Tab cycles Connect tabs. Alt+Left / Alt+Right walk networks from anywhere in the sheet (focus stays in a field unless it is already in the rail). Ctrl+N adds a network and focuses Name. Ctrl+Shift+Delete arms, then removes, the selected network. Enter from Host with an empty nick keeps `Nick is required` and does not start a session. Apply, Discard, and Add network are reachable without a mouse.
- Apply on a live network keeps the connection when only Name, the icon colour or Connect automatically on startup changed, in both clients; the new name shows at once. Host, port, TLS, nick, username, real name, account, bouncer network, autojoin or a password reconnect.
- `connect-disconnect` shows Disconnect next to Apply when the selected network is live or reconnecting. It stops that session, leaves the sheet open, and leaves the profile. Apply starts or reconnects the same network. Connect automatically on startup stays as saved.
- `connect-scrollbar` shows a vertical scrollbar on the form when Password is off-screen, and on the network list once it overflows. The bars stay visible without hover. The form bar does not cover the fields, and the card width stays the same.
- `connect-forget` shows muted accent text links under the password fields when a saved server or NickServ password can be forgotten: `forget saved server password` and `forget saved NickServ password`. Each link is a Tab stop when visible; Enter or Space (or a click) clears that field and deletes the keychain entry immediately. Emptying a password field by editing does not clear a held secret on Apply; forget is the only clearing path. A network behind a bouncer differs: forgetting its password, or emptying the field in the TUI, waits for Apply, since the bouncer has to clear it too. First run skips Forget.

## How to get to it (user POV)

- Launch Omairc with no saved complete profile. The sheet is already open.
- After a profile exists, press `Ctrl+,` or click the small `edit` control in the sidebar header to open it again. The rest of the header opens Status.

## Driving it with control-omairc

Preconditions:

- A default compiled launch (`control-omairc launch`) is titled `chat.freenode.net Status` and shows Connect. That is the desktop entry point.
- `control-omairc launch --demo-server` skips Connect and shows the seeded sidebar. Do not start this recipe there. Do not put both launches in one fence.
- If desktop tools are missing, report the unmet precondition. Do not send input to the user's live window.

```desktop-recipe
launch
wait-title --exact "chat.freenode.net Status"
screenshot --feature connect --name first-run
key --key Tab
key --key shift+Tab
key --key Return
wait-title --exact "chat.freenode.net Status"
```

- **First-run sheet.** After an isolated launch, the title is `chat.freenode.net Status`. Run `control-omairc wait-title --exact "chat.freenode.net Status"` then `control-omairc screenshot --feature connect --name first-run`. That shot is the Connect sheet, before any key. The overlay heading is `Connect`. Name is `chat.freenode.net`, Host is `chat.freenode.net`, port is `6697`, TLS is on, Autojoin is `#omarchy`, `Connect automatically on startup` is off, Nick is empty, the problem line is `Nick is required`, and Apply is muted.
- **Keyboard on first run.** After that shot, the recipe walks one `Tab`, one `Shift+Tab`, and one `Return`. Run `control-omairc key --key Tab`, `control-omairc key --key shift+Tab`, and `control-omairc key --key Return`, then `control-omairc wait-title --exact "chat.freenode.net Status"`. Those keys walk focus and leave the sheet open. Nick stays empty, the problem line stays `Nick is required`, and Apply stays muted. This walk is not claimed as a pixel change. Do not press `Return` again once Apply is focused. `Ctrl+Enter` would Apply. This recipe does not Apply.

## Gotchas

- `run connect` skips `launch` when `doctor` is already healthy and `demo=no`. It does not reset the sheet. A healthy `--demo-server` instance makes plain `launch` fail instead of switching modes. Recipes that need a fresh first-run window need `cleanup` before `run`.
- `screenshot` retries a near-solid grab and fails the run if the frame stays flat. `first-run` is taken before Tab, Shift+Tab, and Return. Those keys are the focus walk, after the sheet is already on screen.
- First run cannot be dismissed. Escape and a click outside the card only work after a complete profile already exists. The overlay covers the sidebar and member list, so those clicks do not switch conversation, open Status, or open a DM.
- Discard on first run restores the suggested Freenode defaults. It does not close the sheet. An incomplete saved profile still opens Connect, but the fields follow that stored draft, not `suggested()`. Isolated `control-omairc launch` uses empty XDG, so it is first-run suggested values. A stored profile with no name uses the host as the name. Name and Host stay independent after that: changing Host does not update Name, so a legacy profile keeps the original host in Name until you edit it.
- Apply on the compiled window starts a real IRC session. That is not this feature's proof, and it does not restore the seeded `#omarchy` sidebar.
- Seeded conversation recipes need `control-omairc launch --demo-server`. They do not start from this sheet.
- Remove is offered on every saved network, the only one included, in both clients. Removing the last network starts the sheet over as on a first run.
- Account, then Bouncer network, sit in the Tab order after Connect automatically on startup and before Password. NickServ comes after Password. Forget links appear only when a stored secret exists. First run skips Add network, Forget, and Remove.
- Enter on a network row selects that network. A second Enter or Ctrl+Return Applies. Enter on Discard, Add network, or Forget activates that control.
- Disconnect stops the selected live or reconnecting session. The sheet stays open. The profile and Connect automatically on startup stay as saved. Apply starts that network again.
- The Preferences tab is global. `Reopen direct messages on startup`, `Open conversations at unread`, and `Show mIRC colors` write immediately and do not use Apply. Enter on those toggles walks focus the same way it does on Connection switches; Space flips the switch. Ctrl+Enter applies the selected network from this tab as well.
- **Show mIRC colors on/off (seeded shell).** First-run Connect has no transcript. Prove paint on `--demo-server` in `#omarchy`: the seeded `dax` line carries mIRC color `04` around `paint-verify` (visible near the bottom of the transcript). Leave colors on (default), `screenshot --feature mirc-colors --name colors-on`, then `send --text "/pref colors off"` and `screenshot --feature mirc-colors --name colors-off`. The stripped grid text still shows `paint-verify`; cell colors or the PNG must change (palette `04` red `#ff0000` when on, theme ink when off). `send --text "/pref colors on"` and `screenshot --feature mirc-colors --name colors-restored` restore paint on that same line. Prefer `compare` across the shots. Connect Preferences → Show mIRC colors mirrors the same shared setting. Do not treat `text` alone as color proof. Do not type a raw `\x03` into the composer over a PTY (it is Ctrl+C).

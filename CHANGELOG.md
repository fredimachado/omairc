# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The desktop client runs user scripts. A script is a JavaScript file in the
  `scripts` folder, and an edit takes effect when you save it. Scripts can
  answer messages and other events, add commands and right-click entries, look
  after a channel, ask you a question, remember things across restarts and get
  a page from a web site. Each runs in a sandbox of its own and does only what
  you agreed to with `/script allow`. The guide is `docs/scripting.md`, with 31
  examples in `docs/scripts/`.
- `/script dangerously-allow-all` gives every script in the folder every
  permission, now and later, and never asks again. The sandbox stays. Add `off`
  to go back to asking.
- `omairc script guide` prints everything a script can do, and
  `omairc script test` runs a script against a pretend network with the real
  sandbox and permission checks. Neither needs a window or a connection. The
  new `omairc-scripts` skill teaches both to AI agents.
- `Shift+F10` or the menu key opens the right-click menu that scripts add to.

### Fixed

- Channel and network names in the desktop sidebar stay on one line and keep
  the same typeface and weight throughout. Some channels showed only `#` or
  lost a trailing `+`. Long names end in `…`.

## [1.13.0] - 2026-12-27

### Added

- The Connect sheet in both clients has Account and Bouncer network fields,
  above the passwords. SASL logs in as `account/network` (or the nick when
  Account is empty), so a soju or ZNC login can pick its upstream network
  without editing the settings file.
- Both clients show every network behind a soju login. Save the bouncer with
  Bouncer network left empty, and each network it has gets its own connection
  and its own section under the bouncer in the sidebar, with no profile to fill
  in. Networks added, renamed or removed on the bouncer follow at once. One that
  the bouncer cannot reach says why under its name. Disconnect and Remove on the
  bouncer cover its networks. A profile that sets Bouncer network stays that one
  network.
- The Connect sheet in both clients adds, changes and removes the networks on a
  soju bouncer. They are listed under the bouncer, with `+ Add to <bouncer>`
  after them, and `edit` on one opens it. Apply waits for the bouncer's answer
  and keeps what you typed, with the reason, when it refuses. A network's server
  password goes into the system credential store once the bouncer accepts it and
  never shows in Status.
- When the network you are connected through comes up or goes down, Status says `Bouncer connected to <network>`
  or `Bouncer disconnected from <network>`, in place of the `BouncerServ`
  notice, which soju no longer sends to such a client. A failure still arrives
  as a `BouncerServ` notice with its reason.

### Changed

- `+ Add network` on the desktop Connect sheet lines up with the network names
  above it instead of being centred.

### Fixed

- Remove in the desktop Connect sheet works on any saved network, as it does
  in the terminal client. It was offered only while another saved network had
  a conversation open, so the only network could never be removed. Removing
  the network on screen moves the window to another conversation, or to the
  Status of a network left; removing the last one starts the sheet over as on
  a first run.
- A network added on the desktop Connect sheet after another was removed no
  longer shows the removed one's "password saved" line.
- Tabbing through a saved password on the terminal client's Connect sheet and
  then applying no longer erases that password, and text pasted into a field is
  no longer dropped when you apply without leaving the field.
- The desktop Connect sheet's footer buttons centre their labels. An armed
  `Remove <name>?` grows to fit the name, up to a limit past which the name
  ends in `…` and the `?` still shows; a long name was cut with no sign.
- Applying a change to a connected network's name, icon colour or `Connect
  automatically on startup` no longer disconnects and reconnects it, in both
  clients. The session uses none of them; the new name shows at once. Changes
  to the server, the identity, the autojoin list or a password still reconnect.
- On a desktop whose keychain answers asynchronously (the Secret Service on
  Linux), the first Connect of a network with no saved password saved it,
  then refused with "The saved password could not be read from secure
  storage." and connected only on a second press. The same happened after
  changing a saved network's host or username. It now waits for the keychain
  and connects on the first press. A network set to connect automatically on
  startup with no saved password never connected at launch for the same reason,
  and now does.
- Clicking anywhere on a network's header in the desktop sidebar opens that
  network's Status, as the highlight under the pointer suggests. Only the icon
  and the name did before. The chevron still only folds the network, and `edit`
  still only opens Connect.

## [1.12.0] - 2026-11-26

### Added

- Request the IRCv3 `invite-notify`, `setname` and `userhost-in-names`
  capabilities. An invite sent to another user now shows as a muted
  `op invited nick` line in an open channel (never in Status, never as a join
  link), a `SETNAME` updates that member's real name live without a transcript
  line, and the member tooltip shows `user@host`, kept current from NAMES, JOIN,
  WHO and CHGHOST. NAMES tokens of the form `@nick!user@host` no longer corrupt
  member nicks.
- Both clients keep each conversation's unsent composer text across a restart in
  `drafts.json` beside `scrollplaces.ini` (same file and format for the desktop
  client and the terminal client). Drafts are written when you switch away, when
  the window loses focus, and on quit, expire after 7 days, and are removed when
  emptied. Status drafts, find queries, Up/Down history lines, and anything that
  looks like a password command (`/msg NickServ IDENTIFY ...`, `/quote PASS ...`)
  are never written. Only `/me ` lines persist among slash commands.
- Replies (`+draft/reply`) and emoji reactions (`+draft/react`, `+draft/unreact`)
  from other IRCv3 clients now show in both clients: a muted `↪ author: text`
  line above a reply that scrolls to the parent when it is loaded (`↪ reply`
  when it is not), and `emoji count` chips under reacted lines, with the nicks
  in the desktop tooltip. Reply context survives restarts through the
  conversation log; reactions are in memory only. Reactions never open a
  conversation, mark unread or notify. Sending is not included.
- Both clients search the history of every conversation with `Ctrl+Shift+F`.
  Results stream in as you type, newest first (capped at 200), from the loaded
  transcripts and then the on-disk logs of known networks, using the same
  case-insensitive plain-text match as `Ctrl+F` plus the author nick. `Enter`
  opens the conversation at that message, by msgid or by the saved-place
  anchor; a line older than the loaded history opens the conversation with an
  `older than loaded history` note. Lines the transcript never stores
  (credentials) are never found.
- The terminal client persists learned STS policies in the shared `sts` INI
  beside `omairc.conf` (same file and layout as the desktop client), so a
  host upgrade to TLS survives a TUI restart. Expired and cleared policies
  are removed from the file; a corrupt or unwritable file never weakens an
  in-memory policy.
- When the shared `sts` policy file is malformed, both clients rename it to
  a non-clobbering `sts.corrupt` / `sts.corrupt.N` backup and rewrite a clean
  file from parseable entries plus newly learned policies, so STS still
  survives a restart. A failed rename leaves the file alone.
- The terminal client paints mIRC foreground and background colors in the
  transcript (default on), with `/pref colors` and Connect Preferences →
  Show mIRC colors sharing the desktop `showIrcColors` setting. Formatting
  stays when colors are off. Toggle refreshes lines already on screen.
- Receive IRCv3 `draft/multiline` batches as one message in both clients: the
  lines are joined with line breaks (`draft/multiline-concat` pieces with none),
  take the sender, time and message id from the batch, wrap at the breaks, copy
  back with their breaks, and notify and count as unread once. A batch nested in
  CHATHISTORY replays the same way, and a batch that never closes is shown when
  the connection ends. Sending multi-line messages is not supported (#478).

### Fixed

- Channel history arrives in order on servers that offer both `chathistory`
  and `znc.in/playback`, such as Ergo. Both clients sent `ZNC *playback PLAY`
  as well as `CHATHISTORY`, and Ergo answers a PLAY with `chathistory` batches:
  the replay on join was taken for the `CHATHISTORY LATEST` answer, and older
  lines from the PLAY landed below the newest page. CHATHISTORY now owns history
  when both are offered, so no PLAY is sent there: channels and restored direct
  messages catch up through CHATHISTORY alone. A bouncer that offers only
  `znc.in/playback` is unchanged. When a server withdraws `chathistory`
  mid-session, the TUI now starts ZNC playback as the desktop client does.
- `/list` recovers after an idle timeout. A timed-out `LIST` whose `323` never
  came made every later `/list` on that network swallow its own end and time
  out too. The timeout now sends a `PING` fence: a late `322` or `323` that
  arrives before its `PONG` belongs to the timed-out request, and the next
  load's own `323` always completes it. The terminal client's `/list` overlay
  also shows the timeout instead of staying on "Loading", and streams rows while
  the load is in flight, as the desktop overlay does.
- The terminal client's `/list` overlay opens with an empty filter, as the
  desktop does, so a filter typed into a dismissed overlay no longer turns the
  next `/list #linux` into "No matches".
- The terminal client renders Status lines through the IRC formatter, as the
  desktop does. A MOTD with mIRC colour codes (Ergo's default colour chart) no
  longer wraps past the Status pane and pushes later lines, such as an invite,
  off screen. Find and copy read Status lines as plain text.
- The terminal client's Connect sheet keeps the focus on the field being
  edited. Typing into Name on a saved network no longer moved the focus onto
  Host and wrote Name's text into it. Ctrl+N and "+ Add network" land on Name,
  as the desktop does.
- The terminal client files a NOTICE that a person sends to you into that
  person's direct message, as the desktop does, and still shows it on Status.
  Server, network, and service notices (NickServ, ChanServ) stay on Status
  only.
- The desktop client restores a saved transcript place once history arrives, and
  no longer saves the "New messages" divider or a day separator as the place.
  Capture anchors on the first restorable row at or below the top of the view.
  A saved line waits for history only while a CHATHISTORY request for that
  conversation is in flight, and gives up once that request settles without the
  line. A waiting place does not advance the server read marker. A transcript
  scroll, or a message sent to that conversation, ends the wait; commands such
  as `/pref` and `/whois` and sidebar or member scrollbar drags do not.
- Loading older history shifts the catch-up row with the prepend, so `Alt+U` and
  the unseen chip stay on the right line. On the terminal client, a restore that
  lands inside the last page follows the end (and publishes a read marker) the
  same way the desktop does, and lines that arrive while a saved place is still
  pending no longer arm `↓ new`.
- The terminal client's `↓ new` no longer appears after an older-history page when
  the view is already caught up. Page Down past the catch-up row keeps the marker
  while unseen rows remain, and `Alt+U` during an older-page load refreshes the
  catch-up sequence so a splice cannot restore a stale landing.
- A channel line filed as only-visible (for example a membership caption) no
  longer reappears unlabeled in the sender's direct message when CHATHISTORY
  query replay arrives for that nick. The claim stays while the channel still
  holds that msgid.
- Both clients send at most one `MARKREAD` set per target unless the timestamp
  moves forward, and never set a marker at or older than the latest known one.
  On reconnect they clear the get dedupe and ask again for the selected DM's
  marker.
- A server that accepts TCP but never answers Cap LS no longer hangs forever.
  Registration times out after 60 seconds with "The server didn't respond" and
  falls into the normal reconnect backoff.
- Linux DNS failures that omit a gai code now read as `no such host` again when
  the host is missing.
- After a successful reconnect, the sidebar subtitle clears the previous
  disconnect reason once registration completes, instead of keeping `last_error`
  over the live state. Desktop and TUI.
- The terminal client no longer reconnects after a fatal failure that followed a
  retryable disconnect request, and a server `ERROR` that arrives after a stop,
  before the socket closes, no longer schedules a reconnect.
- Sidebar network reorder only moves saved profiles. Status-only and Connect
  drafts stay put, so moving the last saved network no longer swaps the
  on-screen list while `networkOrder` on disk stays unchanged. Desktop and TUI.
- Desktop and TUI write `collapsedNetworks` in sidebar `networkOrder` (not id
  sort), so switching clients no longer rewrites the line. Forgetting a network
  updates the profile group plus `networkOrder` and `collapsedNetworks` in one
  conf write. The TUI also removes a stale `collapsedNetworks=@Invalid()` line
  on an empty save; Settings.Sync still skips identical bytes.
- The desktop client no longer writes `collapsedNetworks=@Invalid()` or a second
  preferences flush when a sidebar network is reordered. Network order and
  collapse state persist separately and only when their value changed; an empty
  collapsed list removes the key instead of storing Qt's empty-list sentinel.
- The terminal client keeps a saved sidebar network order across restarts.
  Startup no longer mirrors the id-sorted profile roster into `networkOrder`,
  and saved networks that have not connected yet stay in the restored order.
- The terminal client no longer writes a random `networkOrder` entry to
  `omairc.conf` on every launch when no network profile is saved. The Connect
  sheet draft keeps a fresh in-memory id for display, but startup no longer
  copies that unsaved id into persisted sidebar order.
- Full-line `#` comments in `omairc.conf` (including with leading whitespace)
  are accepted like `;` comments, so a hand-edited file is no longer treated
  as malformed and saves are not silently refused. Values that contain `#` still
  round-trip unchanged.
- A read-only, malformed main settings file reports that it could not be read
  again, and a registry import says it was left unchanged.
- Atomic config and state writes follow symlinked paths to their target file,
  so stow-managed `omairc.conf` (and the shared `sts` cache) keep the symlink
  and persist through the real file. A dangling symlink creates the missing
  target owner-only (0600) when its parent directory already exists; missing
  target directories are not created.
- The terminal client suspends on Ctrl+Z and restores raw mode with a redraw
  after `fg` (and after an external SIGTSTP). Windows has no job-control
  suspend path; Ctrl+Z is a no-op there.
- TUI: after a Kitty graphics probe timeout, Esc followed by `_` or `P` no
  longer holds later keys or re-sends Esc. Only `_G` and `P>|` start a late
  reply drop. Closing the probe input reader stops the stdin copier so the
  next keystroke is not eaten. A second SIGTSTP right after continue can no
  longer stop the process while the tty is still raw.
- TUI: `NO_COLOR` and `CLICOLOR=0` skip the Kitty graphics startup probe so
  the terminal is not left in raw mode and early keystrokes are not wrapped in
  a replay reader. Half-block avatars still follow `COLORTERM`/`TERM`; only
  Unicode placeholders are disabled.
- A conversation left open overnight keeps Today and Yesterday day rules
  current after local midnight and after the clock zone changes.
- Two clients sharing the `sts` policy cache no longer undo each other. A
  client that disconnects or quits refreshes the expiry only of a policy whose
  duration it still holds, so a shorter policy another client saved is kept.
  Lookups and malformed-file recovery prefer the file's policy over a stale
  in-memory one. A policy whose write failed, because the file is read-only or
  malformed, stays in memory and wins lookups until a later write lands, or
  until another client saves a different port or duration for that host or
  clears it while that policy was live. Then the file answers first and the
  policy stays in memory until it expires, so a clear never leaves the host
  without a policy, and this client never writes it back. A missing,
  unreadable, or damaged file does not drop it, and the next successful write
  from this client saves it into the file. A lapsed policy another client saved
  does not replace it. Clearing a host the file does not hold writes nothing
  and does not mark any unsaved policy saved.
- When an STS CAP advertises a shorter duration than the on-disk policy, both
  clients set expiry to now plus that duration instead of keeping the longer
  stored expiry.
- `Ctrl+Q` on the desktop client runs the same close path as the window close
  button: it stops every session so each network refreshes its STS expiry,
  saves geometry and scroll places, and can launch a ready installer update.
  It also works while the shortcuts overlay is open. Logout and SIGTERM still
  exit without that path.
- The `sts` cache keeps only real policies. A group whose name is not a host
  key, or that has no valid port, duration, or expiry, is dropped on the next
  write.
- Pasting multi-line text copied on Windows (CRLF) into the desktop composer no
  longer leaves the message unsendable. Each line break becomes one space.

### Changed

- Desktop modals share one contrasting dim (bright over dark themes, dark over
  light) at alpha 0.3 instead of Qt Material's 0.6. About and Connect use the
  same scrim as Jump, Link, Nick, Inbox, Shortcuts, and the channel sheets.
- Config saves keep an existing `omairc.conf` file mode instead of forcing
  0600 on every write. A new config file is still created owner-only (0600).
- Config saves skip the disk write when settings are unchanged, so
  `omairc.conf` bytes and modification time stay put on a no-op sync.
- Desktop and TUI store transcript scroll places in
  `<state>/scrollplaces.ini` instead of `omairc.conf`. A missing
  `scrollplaces.ini` still reads the legacy `[scrollPlaces]` group from the
  config file once (on macOS both `omairc.ini` and `omairc.conf`, with ini
  winning per network); the first save copies every legacy network into the
  state file, and an empty state file is still written when that seed then
  forgets the only network so the conf cannot bring it back. Later saves go
  only to `scrollplaces.ini` and leave the config bytes alone. An unreadable
  legacy conf refuses the first save instead of creating an unseeded state
  file. Demo mode writes neither file.
- The GPUI desktop client stores window restore geometry and the maximized
  flag in `<state>/window.ini` instead of `omairc.conf`. A missing
  `window.ini` still reads the legacy `[window]` group from the config file
  once; later saves go only to `window.ini` and leave the config bytes alone.
  Demo mode writes neither file. Unchanged geometry skips rewriting
  `window.ini`.
- `/kickban` (`/kb`) bans then kicks in one step on a channel. `/unban`,
  `/quiet`, and `/unquiet` set the matching list modes with the same
  nick-or-mask expansion as `/ban`. `/quiet` and `/unquiet` refuse when
  ISUPPORT `CHANMODES` A omits `q`. `/bans` and `/quiets` inquire the server
  lists and copy `367`/`368` and `728`/`729` into the asking channel as
  whois-style rows. Empty `/ban` still does not list masks (intentional
  cutover: list inquiry stays on `/bans`, not an empty `/ban`). Channel quiet
  is not `/mute`. Desktop and TUI. `--demo-server` advertises `b`/`q` list
  modes and answers those inquiries so offline proof shows the transcript
  rows.

## [1.11.1] - 2026-10-28

### Fixed

- Checking for updates from an installed Windows copy downloads the setup
  again. The HTTP body limit matched the asset size exactly, and ureq then
  failed the end-of-stream read, so About showed "Could not download the
  update."

## [1.11.0] - 2026-10-28

### Fixed

- The composer top rule matches the identity footer divider. The center
  column no longer keeps an always-on 2px drag border that inset the strip.
- An empty CHANNELS heading stays hidden in the sidebar, matching DIRECT
  MESSAGES: the group label appears only when that network has channels.

## [1.11.0rc2] - 2026-10-28

### Changed

- Nick and network icon colors keep the classic palette by default and can
  select the brighter `vivid` set from Preferences → Color palette, with
  `/pref palette vivid`, or `colorPalette=vivid` under `[preferences]` in
  `omairc.conf`. Desktop classic uses the live theme accent for slot 0; the
  TUI classic nick hues stay on the fixed dark fallback accent so they do
  not move with Omarchy theme changes. Vivid uses fixed hues on both clients.
- Per-nick colors hash nicks with FNV-1a, fold the high bits, then take
  modulo the eight-color palette, instead of summing character codes, so
  anagrams and similar short names spread across hues more evenly. A nick's
  color may change once on upgrade.
- Dev builds use an `omairc-dev` config/state tree and `OMAIRC_DEV_HOME`
  (was `omairc-poc` / `OMAIRC_POC_HOME`). Desktop proof scripts and the CI
  recipe job use `verify-omairc-desktop` / `control-omairc-desktop` and
  `test-artifacts/verify-desktop/` (was `*-poc`).
- The desktop release build uses a size-focused Cargo profile (`opt-level = "s"`,
  thin LTO, `strip = "debuginfo"`). On Windows MSVC the product `omairc.exe`
  is about 16 MiB (was about 23 MiB with Cargo's default release settings).

## [1.11.0rc1] - 2026-10-26

### Added

- `/pref colors` and a *Show mIRC colors* switch on the Preferences tab strip
  mIRC foreground and background colors (formatting stays). Desktop client.
- A channel line delivered only to you is marked "only visible to you" in the
  desktop and terminal clients. The mark is used when you have joined that
  channel and the sender is in it. A normal channel line stays unmarked.
- The terminal client wheel-scrolls and clicks rows when started with `--mouse`
  or `OMAIRC_TUI_MOUSE=1`. The pointer path stays off by default, so the
  terminal keeps its own text selection.
- Direct-message avatars in the terminal client use the Kitty graphics
  protocol when the terminal answers the probe, with a half-block raster
  fallback. WezTerm stays on half-blocks because it answers the probe but
  does not draw Unicode placeholders.

### Known regressions

- Screen readers: GPUI has no AccessKit tree yet, so Accessible names and
  roles from the retired Qt shell are gone until upstream GPUI gains
  AccessKit. Surfaces to restore are listed in `client/NOTES.md`.
- KWallet / Secret Service password items created by QtKeychain stay readable
  through the dual-attribute Linux lookup, but a fresh Rust-only install does
  not write QtKeychain-shaped attributes; older third-party readers may not
  see new secrets.
- Wayland minimize / hide: `_NET_WM_STATE_HIDDEN` suspension matches X11;
  some compositors still disagree on when a Wayland surface counts as
  minimized, so background suspension can lag the Qt shell on those setups.

### Fixed

- The terminal client's `/autoaway` settings survive a restart, matching the
  desktop PreferenceStore keys and leaving the one-shot reason unpersisted.
- Transcripts label the first day when it is not today, in the desktop and
  terminal clients. The mark matches a day change, and loading older history
  moves it so a date is not shown twice. On that first message the unread
  mark sits under the leading date rule. That placement is intended, and
  the terminal client draws it the same way.
- A channel already at the history cap, whose oldest day is not today, keeps
  that date rule when a new line arrives. Only the trimmed lines are removed,
  so a reader who has scrolled up stays put. The transcript still rebuilds
  when the oldest day itself changes.
- Loading an older page keeps the line you were reading in place. A date
  rule that appears or disappears above that line no longer shifts the
  desktop transcript, or the terminal transcript when that rule moves onto
  the older lines.
- The terminal client's `Alt+U` keeps `↓ new` while the next unseen row is
  not fully visible. Another press steps to that row, and the view follows
  the end once that landing reaches it. Scrolling back into history already
  read hides the marker until `Alt+U` returns to the unseen run.

### Changed

- Short transcripts and Status grow up from the composer. Page Up still
  anchors history from the first rendered row.
- Terminal member panel, jump cards, and shortcuts sheet draw titles and
  position counters into the rounded border so the content keeps those rows.
- The desktop client is the Rust GPUI binary in `client/` (default `product`
  feature). Arch `PKGBUILD`, `bin/test`, `bin/test-install`, and
  `bin/test-desktop` build and drive that binary. The Qt/qmake tree is gone;
  shared contracts compare the Rust client with the TUI.
- The Arch package depends on `hicolor-icon-theme`, matching the official
  Omarchy package.
- Omarchy edge installs with `omarchy pkg add omairc`. The GitHub releases
  repository remains the install path for Omarchy stable, Omarchy rc, and
  other Arch-based systems.
- `/pref` feedback prints one row per line.
- Nick-targeted non-service NOTICEs are also filed into the DM.
- TLS errors no longer append `(CN=…)`; DNS failures read
  `lookup HOST: no such host`.
- MONITOR while disconnected reports after resolving server features.
- Short dates use a locale-style approximation instead of Qt's.
- Windows and macOS builds no longer ship Qt libraries; the Windows installer
  removes them on upgrade.

## [1.10.3] - 2026-10-13

### Fixed

- Linux pacman packages are built against Omarchy's Qt stack (currently 6.11.x)
  from Arch Linux Archive, not rolling Arch's newest Qt. The 1.10.2 package
  linked against Qt 6.12 and failed to start on Omarchy until Qt caught up.
  Release CI now pins Qt during `makepkg` and rejects binaries that need
  newer `Qt_6.*` symbol versions than Omarchy ships.

## [1.10.2] - 2026-10-09

### Added

- The terminal transcript header shows the channel name, and the topic when the
  channel has one, so the buffer stays identifiable when the server list is
  hidden.
- The terminal client shows a calm notice instead of a broken layout when the
  terminal is below the minimum size.

### Fixed

- On Unix, `Shift+3` types `#` again. The terminal client no longer asks those
  terminals to report every key as an escape code, which turned `#` into `3`
  and dropped AltGr, dead keys, and composed input. Windows still requests that
  mode, plus alternate keys, so shift chords stay distinct.
- The terminal client drops escape and other unused control characters from
  incoming text and from saved history, so a remote message cannot restyle the
  transcript or plant a link whose label hides its target.
- The terminal client gives the transcript a minimum width and shrinks or hides
  the member column on a medium terminal.
- The terminal footer keeps the `Ctrl+/ shortcuts` hint whole on narrow widths,
  drops the version label first, shortens status before hints, and pads the row
  to the window width instead of truncating it.
- The terminal shortcuts sheet lays groups in columns and scrolls on a short
  terminal so the bottom border stays visible.
- The terminal client shows `…` when a label does not fit, instead of cutting the word.

### Changed

- The terminal client keeps the terminal's own background and foreground, so a
  translucent terminal stays translucent instead of painting a solid theme color
  behind the UI.

## [1.10.1] - 2026-10-08

### Changed

- The desktop Status header no longer has a channel field or a Join button.
  Joining still uses `/join` (including from Status), `/list`, an invite, or
  the channel header's Join after a part.

## [1.10.0] - 2026-10-08

### Fixed

- The Windows build keeps Qt Quick Dialogs, so choosing a file can load.
  The terminal client accepts a pasted `file://` path on Windows, including
  a drive letter.
- A refused nick, including 432, 433 after the `nick_` and `nick2` fallback,
  and the other registration refusals, or a registration `ERROR`, shows the
  server's reason on that network and in the open pane. The desktop client and
  the terminal client both stop instead of retrying. A sentence the existing
  transcript or preview redactors reject is left off the connection error and
  off the Status line. A refusal with no usable sentence shows the numeric
  on Status.

### Added

- A direct message shows who you are talking to. The header paints a presence
  dot when the server offers away-notify, the real name under the nick, and
  short labels for an account, an unauthenticated nick, a server operator, and
  a bot. The member tooltip lists the same facts, one per line. A channel
  header keeps the topic.
- Ctrl+K jump matches a channel topic and a person's real name, in both
  clients. Name matches stay above those, sidebar order holds inside each
  group, the list stays at most 20 rows, and a shared name still shows its
  network.
- While the window is unfocused, the title shows a mention or direct message
  with IRC formatting stripped. A muted conversation stays quiet. Focusing the
  window, or opening that conversation, clears it. The terminal client puts
  the same text in the title it already sets.
- A channel name in a message or a topic opens inside the client. A buffer
  that is already open switches to it. A channel that is not already a row
  asks first, and only then joins. The name is recognized from the network's
  advertised `CHANTYPES`.
- The desktop client inserts a web link when you paste, drop, or pick a file
  on a server that offers a file host.
- The terminal client inserts a web link when you paste a file path or pick a
  file (`Ctrl+Shift+U`) on a server that offers a file host. It has no drop
  target.
- Join, part, quit, and nick lines fold together. A leave followed at once by the same nick rejoining is omitted, and a nick chain keeps the final name. `/pref joins` shows every line or hides these lines, including history playback.
- The terminal client catches up on lines that arrived while it was away when
  the server offers chathistory. Open conversations resume with `CHATHISTORY
  AFTER`, and a direct message that was never opened is discovered and filled.
  A closed conversation stays closed. A server without chathistory keeps the
  playback it already had.
- The desktop client catches up on lines that arrived while it was away when
  the server offers chathistory. Open conversations resume with `CHATHISTORY
  AFTER`, and a direct message that was never opened is discovered and filled.
  A closed conversation stays closed. A server without chathistory keeps the
  playback it already had.
- Leaving a channel keeps its row. Join brings that channel back, and Close
  drops a channel you have left. A closed channel stays closed until you join
  it again. A direct message someone else writes after it was closed stays
  open across a restart. A join you did not ask for does not bring a closed
  channel back. The desktop header offers Leave, Join, and Close. Middle-click
  closes a sidebar row. The server buffer can join a channel that is not
  already open.
- The terminal client keeps the same row: `/part` leaves without dropping it,
  `/join` brings it back, and `/close` drops a channel you have left. A direct
  message someone else writes after it was closed stays open across a restart.
  A join you did not ask for does not bring a closed channel back.
- The terminal client marks every conversation read with `Alt+Shift+A`. Sidebar
  badges clear, and that background title clears with them. `Alt+A` still
  prefers a mention, then ordinary unread. When nothing is unread, it opens
  Status for the selected conversation's network. When Status is already open,
  it opens that Status network.
- Tab completes channel names as well as nicks, and Shift+Tab cycles those
  matches backward, in both clients. The first token of a message still gets
  a colon. The composer stops at the focused network's LINELEN, including a
  paste. That length is client-to-server octets with CRLF included and tags
  excluded. An absent token means a classic 512-byte frame (510 bytes on
  Status, and the PRIVMSG body that fits for the open conversation). A larger
  token raises the cap. A smaller token lowers it. `/me ` counts the CTCP
  ACTION wrapper, so a filled action still fits in one frame.
- The desktop client remembers each conversation's scroll position. Switching
  away and back, and restarting, lands on the same line. The end stays pinned
  only when the reader was already there.
- The terminal client remembers each conversation's scroll position. Switching
  away and back, and restarting, lands on the same line. The end stays pinned
  only when the reader was already there.
- The terminal client supports IRC read markers (`draft/read-marker`, and
  `soju.im/read` when that is the only token offered): a server marker clears
  unread another client already read, and Omairc publishes a marker when this
  window is caught up on the selected conversation.
- The terminal client loads an older page when paging to the top of a
  conversation whose server offers chathistory.
- The desktop client marks every conversation read with `Alt+Shift+A`. Sidebar
  badges clear, and that background title clears with them. `Alt+A` still
  prefers a mention, then ordinary unread. When nothing is unread, it opens
  Status for the selected conversation's network. When Status is already open,
  it opens that Status network.
- The desktop client supports IRC read markers (`draft/read-marker`, and
  `soju.im/read` when that is the only token offered): a server marker clears
  unread another client already read, and Omairc publishes a marker when this
  window is caught up on the selected conversation.
- The desktop client loads an older page when paging to the top of a
  conversation whose server offers chathistory.

### Changed

- The terminal client's CTCP `VERSION` reply names the client:
  `omairc-tui https://omairc.app`. The desktop client answers
  `https://omairc.app`. Neither reply includes the build number.

## [1.0.7] - 2026-09-30

### Added

- `install-tui.sh` installs the `omairc-tui` terminal client on Linux or macOS
  without a package manager. It resolves the latest release, downloads the
  static binary for the host OS and architecture, checks its `--version`, and
  installs it under `~/.local/bin`. `install.sh` still installs the Qt client
  only, and now publishes `install-tui.sh` as a release asset too.

### Fixed

- The TUI member column scrolls. A roster taller than the panel always rendered
  from the top, so `Page Up` / `Page Down`, `Home` / `End`, and the arrow keys
  moved the member cursor off-screen with no way to see it. The column now
  slides to keep the focused row visible, matching the desktop client.
- The TUI sidebar scrolls. A roster taller than the left column always rendered
  from the top, so `Alt+Down` / `Alt+Up` walked to a conversation below the fold
  and `Alt+Left` / `Alt+Right` focused a network header below it, both off-screen
  and unreachable without a mouse. The column now slides to keep the selected
  conversation, or the focused network header, visible, matching the desktop
  client's `revealSidebarRow`.

## [1.0.6] - 2026-09-30

### Fixed

- The TUI sends after a sidebar walk. `Alt+Down` / `Alt+Up` moved to a
  conversation but left a previously focused network header armed, so the next
  `Enter` opened that network's Status instead of sending, and the typed line
  stayed in the composer as a draft until a second attempt. A selection change
  now clears the header focus, matching the desktop client.
- The TUI hides the channel member column on the Status console. Connecting a
  second network opens Status while the previous channel stays selected, so the
  old channel's member panel lingered beside the console transcript. Status now
  hides the panel and the console transcript takes the freed width, matching
  the desktop client.

## [1.0.5] - 2026-09-29

### Added

- The terminal client ships as a static `omairc-tui` binary on the same
  GitHub release as the Qt app. Arch installs it with `pacman -S omairc-tui`
  after the existing repository is configured. `go install`, a Homebrew
  formula, and a Scoop manifest point at that same tag. `install.sh` still
  installs the Qt client.
- Native Windows toast notifications for mentions and direct messages. A click
  opens the conversation that raised it, even when the window was closed.
- The TUI writes a crash log to `<state>/omairc/omairc-tui.log`, beside the Qt
  client's `omairc.log`. A recovered Bubble Tea panic and an unrecovered
  runtime fatal both land there with the full stack, so a crash is diagnosable
  after the terminal that printed it is gone. The file stays empty until
  something crashes.

### Changed

- Per-nick colors grew from five hue families to eight in both clients: green,
  cyan, and gold join blue, violet, teal, orange, and rose. A nick's exact color
  can change once on upgrade, because the palette index is the nick hash modulo
  the palette length.
- The TUI composer is a window-level bar spanning the window, independent of
  the sidebar and the member panel, so toggling a column never moves it. The
  slash-completion menu floats over the transcript column without resizing any
  column.
- The TUI sidebar draws a divider rule above every network section after the
  first, so a multi-network roster reads as distinct blocks.
- The TUI transcript keeps the topic header pinned above the scrolling rows,
  which stay packed edge to edge. The sidebar separates its CHANNELS and DIRECT
  MESSAGES groups and its networks with blank lines.
- The TUI composer carries a row of surface fill above and below its input, so
  it reads as a panel instead of a one-row band.
- TUI overlay cards are anchored to a fixed top row, so a shorter jump filter
  or a Connect tab switch no longer moves the card while you work in it.
- The TUI Connect sheet windows its fields on a short terminal, pinning the
  title and the validation and action rows, so the focused field and Apply stay
  reachable.
- TUI member-list nicks carry the transcript's per-nick palette color, so one
  nick reads as the same person in both places.
- The TUI build version moved from the sidebar identity footer to the bottom
  right of the shell footer, trailing the shortcut list.
- The TUI sidebar identity footer is two rows: the initials chip and nick on
  their own row, with the presence word and inbox pill indented below. A divider
  rule above the nick mirrors the desktop identity footer.
- The TUI typing indicator animates in all three surfaces — the member panel,
  the direct-message transcript footer, and the sidebar direct row — with the
  Bubbles Points spinner instead of a static ellipsis.

### Fixed

- The TUI composer publishes typing again: editing a channel or direct message
  on a network that granted `message-tags` sends `+typing=active` TAGMSG and
  clearing or sending the line withdraws it, matching the desktop client. The
  session already built the frames, but nothing in the shell ever reported
  composer text to the controller, so no hint reached the wire.
- The TUI direct-message typing dots keep their own line under the peer's
  message instead of being appended to the end of it. A wrapped body left them
  glued to the last word, as if the text were part of the message. Grouping still
  drops the repeated nickname and avatar, matching the desktop client.
- TUI transcript clocks are shown in the reader's timezone, matching the
  desktop client. A parsed `server-time` tag is stored in UTC, so a message
  carried the wrong hour on any non-UTC machine. The row's clock is localized
  once, which also restores the same-minute grouping the transcript rows and the
  direct-message typing footer share.
- The TUI direct-message typing footer groups under the peer's last message
  again, matching Qt, instead of repeating the peer's nickname and avatar. The
  footer compares the row's clock cell against the current minute, but the two
  were read in different zones, so outside UTC they never matched.
- TUI Tab nick completion now matches Qt: an ambiguous prefix completes to the
  first matching nick, and repeated Tabs cycle through the candidates. It used
  to require exactly one match, so Tab did nothing in a channel where two nicks
  shared a prefix (for example `s` in `#ricing` matching `sam` and `sol`).
- The TUI transcript follows the first conversation to arrive instead of staying
  on Status. Connecting opens Status with nothing selected, so a server's
  auto-join was the first event to claim the selection, and the sidebar and
  member panel switched to the joined channel while the transcript did not.
  Claiming a conversation now closes the console model, and the Status surface
  is derived the way the desktop client derives `consoleVisible`, so clearing the
  selection also returns to Status.

## [1.0.4] - 2026-09-25

### Added

- `Ctrl+Shift+O` opens a link sheet for the current transcript. It lists
  `http`/`https` URLs newest first, filters as you type, and Enter opens
  the URL or joins an INVITE channel on Status.
- `Ctrl+Shift+/` opens About. The chord is blocked while Connect, find,
  jump, nick, link, or inbox sheets are open.
- The session inbox sheet dismisses a row with Delete or its delete
  control without navigating.

### Changed

- The session inbox no longer appends rows for plain direct messages.
  Mentions and highlight hits in a direct message still do.

### Fixed

- A failed profile save or remove is reported on the Connect sheet, and Apply
  no longer closes the sheet when the settings file could not be written.
- SASL PLAIN credentials longer than one `AUTHENTICATE` chunk are sent through
  the existing chunk framer, including the empty continuation when the base64
  encoding lands on a 400-byte boundary.
- `httpUrlAt` keeps balanced parentheses and brackets in URL paths. Trailing
  `)` or `]` is stripped only when the close count exceeds the open count
  inside the match.
- Transcript and CLI cursor filenames are Windows-safe and respect server
  casemapping. Existing logs migrate on read.

## [1.0.3] - 2026-09-24

### Fixed

- The About update checks click the status line after it can accept a click,
  and the half-page transcript scroll test no longer times out the package
  check.

## [1.0.2] - 2026-09-24

### Added

- Page Up / Page Down (and Shift variants) page the member nick list when it
  has keyboard focus. Home / End jump to the first or last nick. Transcript
  paging is unchanged while the composer is focused.

### Changed

- Connect tabs cycle with `Ctrl+Tab`. `Ctrl+Shift+Tab` no longer switches them.

## [1.0.1] - 2026-09-24

### Fixed

- An in-source build no longer hides the generated version header. A later
  shadow build still reports `OMAIRC_BUILD_VERSION` from `omairc --version`,
  so the Arch package check can see the override.

## [1.0.0] - 2026-09-23

### Added

- Omairc requests `znc.in/playback` when a bouncer offers it together with
  `batch`. After registration it sends `ZNC *playback PLAY`, starting from
  each target's stored server-time, or `0` on the first attach. A channel
  `PLAY` is sent again on self-JOIN until a playback batch for that channel
  is kept. Replayed lines stay muted backlog and are not duplicated. A
  bouncer that replays without the cap is unchanged.
- SASL uses SCRAM-SHA-256 when the server advertises it, and PLAIN otherwise.
- IRCv3 `account-tag`, `account-notify`, and `extended-join`. Omairc keeps
  each nick's services account and shows it in the member list, on message
  headers, beside your nick, and on the join line only when it differs from
  the nick.
- `--demo-server` seeds IRCv3 service accounts so the member list, message
  header, and identity footer can show an account that differs from the nick.
- `--demo-server` keeps profiles, preferences, open directs, transcripts, and
  window geometry in memory instead of writing them to your config. On Windows
  it also redirects `QSettings` into that temporary tree so ignores, highlights,
  mutes, and monitors never touch the registry.
- `/pref` reads and sets the Preferences toggles from the composer. Bare
  `/pref` prints all three. A name (`directs`, `avatars`, `unread`) prints
  one, and `on` or `off` changes it. Completion offers the names, then
  `on` and `off`. Asking about avatars also prints the IP note.
- On a Windows Inno Setup install, Check for Updates downloads the new setup in
  the background. The About line and the footer version then read
  `Restart to update` and open the installer wizard. Closing the window after
  the download has finished opens that same wizard. Portable copies still open
  the GitHub release page.
- A network remembers the `/avatar` URL and sends it again after connect when
  the server offers metadata.
- Connect preference toggles show help on hover and keyboard focus, the same
  way the connection fields do.
- `/autoaway` writes a Status line when the idle timer trips and when activity
  clears it. Turning `/autoaway` off still clears AWAY without that return line.

### Fixed

- `Ctrl+C` copies selected text in a message, whois line, or Status line. The composer keeps focus. A selection in the composer still copies that draft.
- Demo `PRIVMSG` seed lines combine `account` and `time` in one IRCv3 tag
  section so tagged history replays parse.
- Repeated `account` tags with the same value no longer repaint the open
  transcript; logout and real account changes still refresh member rows and
  headers.
- Message headers clamp long account labels like the member list and identity
  footer.
- Windows builds ship `qsvg.dll` so the About logo loads. qmake no longer
  uses a leftover Linux QtKeychain tree.
- The Homebrew cask follows Homebrew 7, so `brew install` no longer warns
  about deprecated `url` `verified` and `preflight`.

### Changed

- The scroll-down chip keeps an accent dot while it is visible. The arrow bounces five times when a new line arrives below a scrolled-up transcript, including when there is no New messages mark. It does not bounce merely because the chip is on screen.
- Open conversations at unread is on by default.
- The shortcut sheet no longer lists `/disconnect`.
- The public description now says simple.

## [0.9.1] - 2026-09-21

### Added

- Chat that arrives in the open channel or DM while the window is unfocused is
  now treated as unread: the New messages mark plants on the first live line
  and, when focus returns, the transcript lands on that mark instead of being
  pinned to the bottom. Replay while that conversation is open and the window
  is unfocused still does not plant the mark. Status keeps following the end.
- When a New messages mark is visible and the transcript can still scroll down,
  a scroll-down chip stays armed until the viewport reaches the bottom, with a
  subtle bounce to draw attention.

### Changed

- Transcript rows for nick mentions and `/highlight` hits use a softer wash so
  mentions stay noticeable without dominating the transcript.

### Fixed

- Connecting through ZNC now plants the New messages mark on the first
  auto-selected channel. `znc.in/playback` was landing while that buffer was
  already focused, so the mark never appeared there even though other channels
  got it. Unread and mention badges stay at zero.
- `./bin/install` (makepkg) no longer warns about an unused composer surface on
  `/status` `/avatar` watches, or a missing `CredentialKey::purpose` initializer.

## [0.9.0] - 2026-09-21

### Added

- IRCv3 `labeled-response`. When a network advertises it (and `message-tags`),
  Omairc tags outbound WHOIS and CTCP `/ping` `/time` `/version` with a unique
  `label` and routes the matching reply — including `labeled-response` batches —
  to the asking transcript. Unlabeled servers keep the existing nick-keyed
  watches. Composer PRIVMSG/NOTICE sends stay unlabeled.
- `Shift+Page Up` / `Shift+Page Down` scroll the conversation transcript
  and Status by about half a page. Unmodified Page Up / Page Down stay
  the full hop. The composer stays focused; both chords are disabled
  while Connect or the shortcuts overlay is open.
- `Ctrl+Home` / `Ctrl+End` jump the conversation transcript and Status
  to the top / bottom. `Ctrl+End` resumes follow-the-end. The composer
  stays focused; both chords are disabled while Connect or the shortcuts
  overlay is open.
- Transcript rows for nick mentions and `/highlight` hits get a calm wash so
  they are easy to scan.
- Global `/autoaway` idle timer (off by default). `/autoaway 15` or
  `/autoaway 15m` enables a timeout in minutes; `/autoaway reason` stores a
  default AWAY text; extra text on a duration is one-shot. It is not
  `/status` and does not replace manual `/away`.
- Session inbox waiting list for background mentions, highlight words, direct
  messages, channel invites, monitored-nick online edges, and self-kicks.
  The identity footer shows an `inbox` mark with a count badge;
  `Ctrl+Shift+A` opens a sheet to walk and activate rows. Selecting the
  matching conversation from the sidebar consumes related rows.
- Sidebar network order and per-network collapse persist. `Alt+Shift+Left` /
  `Alt+Shift+Right` collapse or expand the focused network; a header chevron
  toggles the same state. `Ctrl+Alt+Shift+Left` / `Ctrl+Alt+Shift+Right`
  collapse or expand every network. `Alt+Shift+Up` / `Alt+Shift+Down` reorder
  the focused header. Custom order and collapsed ids live in preferences.
- `/list [mask]` opens a searchable overlay of channels on the focused network (name, users, topic; Enter joins). Each network keeps that LIST in memory until disconnect, so opening `/list` again with the same mask is instant; `/list` while the overlay is open refreshes. `322`/`323` stay out of Status. `--demo-server` answers LIST, including unjoined `#linux` / `#random` (omarchy) and `#debian` (oftc).
- A centered New messages unread mark in conversation transcripts, planted
  on the first chat that arrives while the buffer is unselected. Find skips
  it. History splices plant the mark on the arriving sequence rather than
  the join line.
- Preferences → **Open conversations at unread** (default off). When on,
  switching or jumping to a different conversation lands on the New messages
  marker instead of the bottom. An already-focused buffer is left alone;
  Status still pins to the end.
- IRCv3 `MONITOR` watch lists. `/monitor <nick>`, `/unmonitor <nick>`, and
  `/monitored` persist per network, re-subscribe after ISUPPORT, and write a
  Status line on real online/offline edges. Unfocused desktop notify follows
  mentions, including mute, without toast spam on reconnect hydration.

### Changed

- The `Ctrl+/` shortcuts sheet groups chords under MOVE, JUMP, WRITE,
  WINDOW, and CONNECT headings and pairs opposite network collapse/expand/move
  rows. `Ctrl+Shift+S` sits in WINDOW alongside the members-panel chords.
  Connect-sheet chords live under CONNECT so `Ctrl+N` / `Ctrl+Enter` are not
  read as global.
- Connect sheet keyboard: Tab still walks the whole sheet and arrows stay
  in-region. Sheet-wide `Ctrl+Tab` / `Ctrl+Shift+Tab` switch tabs,
  `Alt+Left` / `Alt+Right` walk networks (focus stays in the field unless
  already in the rail), `Ctrl+N` adds a network and focuses Name, and
  `Ctrl+Shift+Delete` arms then removes the selected network. `Ctrl+Enter`
  applies the selected network from Preferences as well.
- Pull-request and `main` CI no longer package or upload Windows/macOS
  installers, zips, or the Arch snapshot. Use a manual workflow run when you
  need those artifacts; version tags still package and publish. Intel macOS
  pull requests skip the portable test rebuild (Linux and Apple Silicon still
  run it).

### Fixed

- `/list` overlay topics strip mIRC colors and keep bold, italic, and
  underline the same way chat transcripts do.
- Desktop notifications and portal theme reads no-op immediately when
  `DBUS_SESSION_BUS_ADDRESS` is `autolaunch:` or a `unix:path` that does
  not exist, instead of blocking on `QDBusConnection::sessionBus()`.
  An unset address still uses the normal session bus.
- `/list` recovers when the server answers `263`/`416` or goes silent:
  the overlay leaves "Loading channels…", Status gets the reason, and a
  later `/list` sends LIST again. A `323` from a timed-out LIST that
  arrives after that retry — including after the retry's `321`/`322` —
  does not complete the new load. `/list` while
  another network's LIST is in flight shows that network's own rows
  instead of the previous overlay.
- macOS relocatable builds load Quick Controls when `Contents/MacOS/omairc`
  is started through a symlink. Qt otherwise skips the bundle `qt.conf` and
  fails with `qtquickcontrols2plugin not found`. The Homebrew PATH helper
  already execs the binary inside `omairc.app`.
- Sidebar network chords (`Alt+Left` / `Alt+Right`, collapse/expand, and
  collapse-all) work from the composer on macOS instead of moving the caret.
  Collapse-all matches Command as `MetaModifier` in `Keys.onPressed`. The
  shortcuts sheet and Connect hint show `Cmd` and `Option` in place of `Ctrl`
  and `Alt`.
- `--demo-server` answers client `PING`, so the idle-socket watchdog no
  longer drops the loopback session after a silent minute.

## [0.8.3] - 2026-09-20

### Added

- A Homebrew cask (`Casks/omairc.rb`) for the notarized macOS GitHub zips. `brew tap fredimachado/omairc https://github.com/fredimachado/omairc` then `brew install --cask fredimachado/omairc/omairc` installs `omairc.app` into `/Applications` and puts `omairc` on `PATH`. Uninstall leaves profiles and logs; `--zap` removes `~/Library/Preferences/omairc` and `~/Library/Preferences/State/omairc`. Version tags rewrite the cask `version` and `sha256`s.

## [0.8.2] - 2026-09-19

### Fixed

- macOS GitHub zips were notarized and stapled but Gatekeeper still blocked a
  quarantined download. The app disabled library validation while shipping a
  QtKeychain `LC_RPATH` into the CI Qt prefix and unused SQL plugins that load
  Postgres.app / Homebrew libraries. Relocatable builds now keep library
  validation on, strip those dangling load commands, and `syspolicy_check`
  the bundle the way a downloaded copy is assessed.
- macOS GitHub zips were about 45 MB because aqt's `clang_64` Qt kit is
  universal and `macdeployqt` copied unused Quick Controls styles, Widgets,
  and SQL plugins. Relocatable builds now thin to the host architecture and
  prune those extras, matching the Windows deploy.

## [0.8.1] - 2026-09-19

### Added

- `/znc <text>` sends `PRIVMSG *status <text>` on the focused network, the same way `/ns` talks to NickServ and `/cs` talks to ChanServ. Empty `/znc` is refused. Replies from `*status` stay on the Status console and do not open a DM. This is not `/status`.

### Changed

- macOS CI selects Xcode 16.4 with `maxim-lobanov/setup-xcode` on `macos-15` and `macos-15-intel` (Qt 6.8.3; `macos-latest` is macOS 26 and no longer ships Xcode 16). After notarization and stapling, tag releases run `spctl --assess --type execute --verbose=4` so Gatekeeper rejection fails the job. Official GitHub Actions in that workflow use their current Node 24 majors.

### Fixed

- Sidebar navigation (`Alt+Up`/`Down`, `Alt+Left`/`Right`, `Alt+A`, `Ctrl+K`, reveal) reads `irc.conversations` and `connection.networks` through the list models instead of scanning QML children, so released delegates no longer trigger `QQmlVMEMetaObject` warnings on startup.

## [0.8.0] - 2026-09-19

### Added

- Status formats the connect-time server report instead of raw numerics: `CAP LS`/`ACK`/`NAK`/`NEW`/`DEL` read as `Server supports`/`Acknowledged`/`Rejected`/`Server added`/`Server removed` with pipe-separated tokens, outgoing `CAP REQ` as `Requesting`, `004` fields as labeled `Host`, `IRCd`, `User modes`, `Channel modes`, and `Parametric channel modes`, and LUSERS numerics (`250`–`255`, `265`, `266`, `396`, among others) as their text. `--demo-server` seeds that burst.
- Clicking the sidebar version opens an About sheet with the Omairc logo, an open-source GitHub link, and Check for Updates against the latest GitHub release. A 50% dimmer covers the window; a left-click on that dimmer dismisses the sheet, matching Connect.
- A Name field on the Connect sheet, above Host. That name is what the network list, sidebar, and `omairc connections` / `status` rows show. Older configs without a name keep using the host. Name and Host stay independent: editing Host does not rewrite a loaded name.
- A vertical scrollbar on the member list when a nick list overflows, appearing on scroll or hover like the sidebar, so long channel rosters are discoverable without permanent chrome.
- `/avatar [url|email]` sets the local user's standing avatar metadata. HTTPS URLs pass the same safety checks as peer avatars; email addresses store a Gravatar SHA-256 HTTPS URL with `{size}` and `d=404`. Empty `/avatar` echoes the stored URL (clickable when HTTPS). Sole `/avatar clear` unsets the key.
- `Ctrl+Shift+S` collapses and restores the left server list column. Collapsing changes its width rather than hiding the column, so `Alt+Down` / `Alt+Up` still walk conversations while it is out of view, and `Alt+Left` / `Alt+Right` brings it back. Collapsing drops the focused network header so `Enter` in the composer sends again. The chord is in the shortcuts sheet.

### Changed

- Connect is a window-level modal. The sidebar and member list cannot be used while it is open. Escape and a click outside the card still dismiss it after a profile exists; first-run still cannot be dismissed. The dimmer is 50% transparent so those columns stay visible behind the sheet.
- `/status` and `/avatar` replies (inspect, set/clear confirmation, and errors) copy into the selected conversation transcript when one is open, including from the Status composer. `/status [text]` sets standing status; empty `/status` echoes the current value; sole `/status clear` unsets it.

### Fixed

- Channel-targeted service PRIVMSG, including Ergo's HistServ join/quit history replay, no longer floods the Status console.

## [0.7.0] - 2026-09-18

### Added

- IRCv3 `draft/ICON` shows the server icon in the sidebar network square when the URL is safe and loads; otherwise the initial letter and palette color stay. `--demo-server` ships a bundled `qrc` icon for the omarchy seed network.
- IRCv3 `draft/metadata-2` now covers peer `avatar`, `status`, and `bot`, plus WHOIS extras (`display-name`, `pronouns`, `homepage`, `color`). Member, nick picker, transcript, and DM circles load an HTTPS avatar when it is safe; a bad URL keeps the initial. Bots get a small mark next to the nick. Standing `status` stays separate from AWAY. `--demo-server` ships bundled `qrc` avatars for `mira`, `anna`, and `kai` so glyphs reach `Image.Ready` without outbound HTTPS.
- `/status [text|clear]` sets or clears the local user's standing metadata without reconnecting. Empty `/status` echoes the current value. Networks that do not grant metadata say so on Status or the asking transcript. Success waits for the server's `761` / `766` reply; legacy numerics and `FAIL METADATA` codes (`KEY_NO_PERMISSION`, `VALUE_INVALID`, `RATE_LIMITED`, and kin) surface the failed set/clear on Status or the asking transcript instead of an optimistic echo. Capability values honor `max-subs` (status-first subscriptions) and `max-value-bytes` (including an explicit `0`, which refuses non-empty text locally) with a 512-byte client ceiling.
- Preferences → **Show peer avatars** (default on) gates automatic avatar fetches. Turn it off to keep avatar hosts from seeing your IP on busy channels; the HTTPS URL policy still fails closed either way.
- Native macOS build and CI artifacts (`omairc-*-macos-arm64.zip` and `omairc-*-macos-x64.zip`). `bin/build-macos` Developer ID signs when `CODESIGN_IDENTITY` is set. GitHub Actions notarizes and staples on version tags; pull-request zips stay signed but not notarized because Apple can hold a new Developer ID In Progress for hours. Tag releases refuse to ship an ad-hoc bundle. Local Homebrew-Qt builds stay ad-hoc.
- `omairc conversations` includes `topic` on channel rows.
- The Windows build embeds the app icon in `omairc.exe`. Explorer, the title bar, and the taskbar use it instead of the default executable mark.
- A per-user Inno Setup installer (`omairc-*-windows-x64-setup.exe`) on each version tag, next to the portable zip. `bin\package-windows.bat` compiles it from the windeployqt tree. Start Menu and user PATH are created; config is left alone on uninstall.

### Changed

- `/part` drops the local channel conversation. PART is written only when the buffer was joined, so a failed `/join` window can be dismissed without a 403. `/leave` is the same command. Named channels that were never opened still send PART. A delayed self JOIN after that dismiss sends PART and drops the buffer instead of resurrecting a channel the user already left.
- `omairc send` returns exit 2 with `"uncertain": true` after a successful local-socket write of the send request when the CLI does not get a readable reply, so agents do not double-send on a lost ack.
- CLI JSON rows omit empty strings and `false` flags so agent payloads stay small. Missing means that default. Numbers such as `unread` stay. Top-level `"ok": false` on errors is unchanged.
- The Windows portable tree ships `msvcp140` and `vcruntime140` next to `omairc.exe` so a user-mode install does not need `vc_redist`. `bin\build.bat` copies those DLLs from `VCToolsRedistDir`. It does not pass `windeployqt --compiler-runtime`: on MSVC that switch only adds an unused `vc_redist.x64.exe`.

### Fixed

- Join failure `448` (illegal channel name) copies into the selected channel transcript as well as Status, like the other join errors.
- Intel macOS builds skip the Apple Silicon `-include arm_acle.h` workaround, so Qt 6.8 compiles on `macos-15-intel` instead of failing with "ACLE intrinsics support not enabled."
- Hostname image fetches keep the hostname on the HTTP request while still pinning TCP to one pre-validated address, and parse response headers case-insensitively, so Cloudflare (Unreal `draft/ICON` favicon) is not 403'd.
- Avatar fetches refuse decompression bombs whose declared or decoded dimensions exceed a fixed budget, and hostname HTTPS GETs pin to one pre-validated address so QNAM cannot re-resolve (DNS rebinding).
- Closing the last direct message refreshes `connectionStatus` when focus falls back to another network, so the identity footer and Status header no longer keep a stale Connected mark next to the new nick.
- The identity footer shows `offline` with a muted mark when the focused network is not Connected, matching the sidebar network status. It still shows `away` or `available` only while Connected.
- Opening the Windows window from Explorer or the Start Menu no longer flashes a console. `--help` and the local CLI still print in cmd or PowerShell by attaching to the parent terminal.
- Windows uninstall removes the install directory from PATH before the files, so a silent uninstall cannot leave the entry behind.
- `bin\build.bat` finds `vswhere.exe` when `cl` is not already on PATH. Delayed expansion cannot read `%ProgramFiles(x86)%`.
- The Windows installer and `LICENSE` copyright name Fredi Machado.
- The Windows installer treats expanded and unexpanded PATH entries as the same directory, so a `%LOCALAPPDATA%\Programs\Omairc` entry is not duplicated on install and is removed on uninstall.

## [0.6.0] - 2026-09-17

### Added

- A native Windows build. `bin\build.bat` and `bin\build.ps1` produce a portable tree next to `omairc.exe`. CI uploads that tree as an artifact; each version tag also publishes `omairc-*-windows-x64.zip` on the GitHub release. Portal text scale, desktop notifications, and the Omarchy theme watch stay Linux-only.
- `install.sh` adds the omairc pacman repository from the latest GitHub release and installs the package. Safe to re-run. Served from main and as a release asset for a version-pinned URL.

### Changed

- `/join` opens the last named channel as soon as the JOIN is sent, including `/j` and a Status submit. Multiple names land on the last one.
- Our CTCP `VERSION` reply no longer reveals the build number. It answers `https://omairc.app` instead.
- The scalable app icon puts the Omarchy mark behind the hash.

### Fixed

- `/query` clears the composer and focuses the new direct message. The command no longer stays as a draft on the source buffer or the new query. A refused `/query` stays in the composer, including on Status.
- A successful `/join` is consumed from the composer before the window switches, so it cannot remain as a draft on the previous conversation.
- A failed `/join` copies the server's reason into the selected channel transcript as well as Status.
- `/away` and `/back` mark our own nick away or online on every channel member row when `306` / `305` land, even when the server does not echo our own away-notify. The identity footer already had that fact; the panel and the nick picker now match it.
- A direct-message sidebar row's presence dot follows shared-channel membership and away facts (online, away, or unknown) instead of a hard-coded green mark. A peer who quits no longer looks available. The dot stays hidden when `away-notify` is off, like member rows.
- Windows CLI output works: the Windows build uses the console subsystem so `--help`, `--version`, and control commands print in a terminal or into a redirect, then `FreeConsole()` drops that console when opening the window. The local server uses a named pipe (`omairc`) instead of a drive-letter path that `QLocalServer` cannot listen on.

## [0.5.0] - 2026-09-16

### Added

- The sidebar identity footer shows the running app version on the right, next to the nick.
- `/ping [nick]`, `/time [nick]`, and `/version [nick]` send those CTCP queries. Empty form uses the open direct message. Replies copy into the asking conversation, like `/whois`. Status stays the log. Channel targets are refused. `--demo-server` answers those queries so the transcript row shows up without a live peer.
- Direct messages the user opened or replied to come back on the next connect. A query the user never touched stays session-local. Preferences has a global `Reopen direct messages on startup` toggle, on by default. Turning it off stops restore but still records engaged targets under `[openDirects]` in `omairc.conf`, so turning it back on can reopen them. `Ctrl+W` drops a query from that set. NickServ and other service queries are not restored. Replayed history stays muted, with no unread badge or notification. Restore waits until after ISUPPORT (`376` / `422`).
- Jump to a channel nick with `Ctrl+Shift+K`. Type filters the current channel's members, Up/Down highlight, Enter opens or creates that DM, Escape dismisses. The `ONLINE` heading opens the same sheet. Disabled on direct messages and Status.

### Changed

- Connect is tabbed. Connection holds the per-network profile. Preferences holds global settings such as reopening direct messages. Enter walks to the next field. `Ctrl+Enter` applies. The network rail owns Up/Down/Home/End and shows a `Ctrl+/` shortcut hint. Server password (PASS) and NickServ password are labeled apart, with the SASL fallback in the NickServ help. Closing the sheet returns focus to the composer.
- Direct-message typing sits in the transcript, in the slot the peer's next line will occupy. It groups with that peer's last message in the same minute; otherwise it shows their avatar. Channel typing stays on the member row.
- The member panel and `omairc names` list nicks by the server's `PREFIX` rank, highest first, then nick. Tab nick completion stays alphabetical.

## [0.4.0] - 2026-09-14

### Added

- `omairc read`, `omairc names`, and `omairc conversations` snapshot the running window as JSON. An agent can fetch recent chat, a joined-channel member list, and the channel and DM list without changing the UI selection. `read --unread` is a CLI cursor under `$XDG_STATE_HOME/omairc/cli-cursors/` and does not clear GUI unread or mention badges. `--since` and `--unread` keep the newest 100 lines and set `"truncated": true` when they drop older ones. The unread cursor tie-breaks same-millisecond lines with a per-conversation sequence so empty `msgid` tags do not drop later arrivals.
- Conversation transcripts persist under `$XDG_STATE_HOME/omairc/logs/{networkId}/{target}`. Join and opening a DM reload the tail as muted backlog. Lines that `IrcSecretPolicy` redacts are not written.
- Live transcripts insert a centered date mark when the local calendar day changes. The label is `Today`, `Yesterday`, or the locale short date. Status stays a raw console.
- Chat bodies render bold, italic, and underline. Topics, Status, find, and notifications stay stripped plain text.
- Click a chat or action author or avatar to open or create a DM, same as the member panel. Self, events, WHOIS, and grouped follow-up rows stay inert.
- Activating a desktop notification raises the window and opens that conversation. A missing DM is created the same way a member click is.
- `/highlight <word>`, `/unhighlight <word>`, and `/highlights`. Each network keeps its own list, persisted next to ignore. A whole-word hit increments mentions and notifies like a nick mention. Clearing the network drops the list.
- `/mute [target]`, `/unmute [target]`, and `/muted`. Each network keeps its own list by conversation key. Chat still arrives. Mentions do not notify, increment, or badge. `Alt+A` skips muted mentions. Opening the buffer does not unmute. `/close` and clearing the network drop the flag. Status `/mute` without a target is refused.
- `/disconnect [reason]` stops the focused network. `/quit` is the same command. Connect shows Disconnect next to Apply while that network is live or reconnecting. The profile, sidebar, and other networks stay.
- Empty `/join` joins the latest inbound invite for that network. Clicking the channel token on the Status `INVITE` line does the same. A new invite replaces the stored one. Ignore still drops invites from ignored nicks.
- A successful keyed self JOIN stores the key beside the Autojoin names. Welcome sends `JOIN #chan key`. Part and kick drop both. The Connect field stays names only.

### Changed

- New networks mint an 11-character base64url id instead of a UUID.

### Fixed

- The Ctrl+K jump field no longer overlaps its hint with the focused border. The hint stays inside the field as "Jump to conversation…" until you type.

## [0.3.0] - 2026-09-12

### Added

- IRCv3 `server-time`. Omairc requests the capability whenever the server advertises it, so a server that gates the `time` message tag behind it now sends real timestamps instead of folding them into the message body.
- Bouncer buffer replay on attach. A `znc.in/playback` batch now lands as backlog in muted text instead of as live traffic, so reattaching after a day away no longer raises unread counts or announces yesterday's mentions as new desktop notifications. A channel buffer splices above the join line. A query buffer opens its direct message only when the backlog holds a line somebody else wrote, so an outbound `/msg` that the bouncer kept in a buffer still opens nothing. Replay needs only the `batch` capability, which is what a bouncer offers.

### Changed

- `--demo-server` seeds the real `IrcController` in-process. `--mock` and the
  QML prototype sidebar are gone. `OmaircWindow` requires `irc`; a null
  binding no longer loads mock conversations.
- A sender Omairc could not reply to no longer opens a conversation or notifies. A bouncer's `*status` and its `***` playback markers stay on the Status console, where every inbound line is already logged. A nick starting with a digit is still a person and still opens a direct message.

### Fixed

- The Connect form scrollbar no longer covers the fields, and the card width stays the same.
- `Ctrl+F` find works on live conversation and Status transcripts. Empty first press enters find and waits. The composer shows Find. Matches include author and body, or Status label and text. The current row uses the selection color.

## [0.3.0alpha] - 2026-09-11

### Added

- Passwords stored through QtKeychain in the desktop Secret Service. If that service is unavailable, the secret stays session-only and Connect says so.
- Connect **NickServ** field beside Password. Password is connection `PASS` only, except the one-field SASL compatibility row. NickServ is SASL PLAIN when the server offers it, otherwise `IDENTIFY` after welcome and before autojoin. Both secrets use the Secret Service store. Forget and startup focus are independent.
- `/ignore <nick>`, `/unignore <nick>`, and `/ignored`. Each network keeps its own list. Private messages, notices, and invites from those nicks stay off Status and do not open a direct message. Channel text stays visible. Clearing the network drops its list.
- IRCv3 CHATHISTORY on channel join. After a successful self JOIN, Omairc sends `CHATHISTORY LATEST` when the server advertised `chathistory` or `draft/chathistory` plus `batch`. Replayed lines keep their original times and stay unread. The body uses muted text. A server that never offers the cap still starts empty.
- `/whois` replies copy into the asking conversation as wrapped event rows. A Status `/whois` stays on Status.
- Desktop notification for a direct message when the window is unfocused, even when the body has no nick.
- Connect sheet is keyboard-complete. Tab reaches Add network, Forget, Discard, and Apply. Enter Applies from fields, or from a selected network row on the second press. Overflowing lists show a scrollbar.
- Jump to a channel, direct message, or Status with `Ctrl+K`. Type to filter, Up/Down to highlight, Enter to jump, Escape to dismiss. Disabled while Connect is visible.
- Walk sidebar network headers with `Alt+Left` / `Alt+Right`. Enter opens that network's Status. `Ctrl+,` opens Connect for the focused header, including a network with no conversations.

### Changed

- A network drop keeps the session reconnecting with the existing backoff until `/quit` or Connect stops it. Status stays reconnecting.

### Fixed

- Channel topics and join, part, quit, and nick event rows render as plain text. Server-controlled markup no longer becomes rich text.
- QtKeychain `OtherError` is a storage error, not "unavailable".
- Connect automatically on startup does not start a network whose saved secret cannot be read. The password field is focused instead.
- First-open Connect focuses Nick or Host so Enter Applies. Discard undoes an unstored Add.
- Chat, action, and playback clocks use local time.
- Incoming NickServ PRIVMSG stays on Status and does not open a direct message.

## [0.2.0] - 2026-09-10

### Added

- Concurrent network connections. Add more networks from the Connect sheet. Each network keeps its own channels, direct messages, nick, Status, and connection state in the sidebar.
- Optional “Connect automatically on startup” per network (off by default).
- Source install script (`./bin/install`) that builds and installs a pacman package from the checkout.
- Single-process desktop: a second launch raises the existing window instead of starting another nick.
- Local CLI on the running client over `$XDG_RUNTIME_DIR/omairc.sock`: `connections`/`list`, `status`, `send`, and `raise`.
- `omairc --help` and `omairc <command> --help` print usage and exit without a window or a socket. Install ships bash completion for the same verbs.
- Warning and error log at `$XDG_STATE_HOME/omairc/omairc.log` (owner-only). Secondary raises and CLI help do not create the file.
- Per-conversation composer drafts, including Status. Enter still sends; Up/Down still recall sent lines.
- Find in the current buffer from the composer (`Ctrl+F`). Enter or `Ctrl+F` goes to the next match and wraps; Escape restores the draft.
- Clickable `http`/`https` links in chat and Status. `javascript:` and `file:` stay closed.
- Desktop notification for a mention when the window is unfocused.
- Typing indicator on an existing direct-message row when that peer is typing in the background.
- Multi-channel `/join` with optional keys. Bare names get a `#` prefix. Keys stay out of Status and logs.
- Status hides service IDENTIFY, OPER, and MODE keys the same way as PASS and JOIN. The wire still carries the real bytes.
- Direct CTCP `VERSION`, `PING`, and `TIME` replies (NOTICE), shown on Status. Channel broadcasts are not answered. Replies are rate-limited to once per nick per 5 seconds.
- Nick-in-use fallback during registration: on `433` before welcome, try `nick_` then `nick2` before failing the session.
- Reconnect as soon as the network is reachable again while waiting on the backoff timer.
- Idle-socket watchdog after welcome: ping a silent connection, then fail with Network and reconnect if it stays quiet.
- IRCv3 `time` tag on chat, action, and typing events when the value is valid ISO 8601.
- Latin-1 fallback for invalid UTF-8 inbound text. Outbound stays UTF-8.
- IRCv3 standard replies on Status: `FAIL` is Alert, `WARN` and `NOTE` are Info. They do not drop the session.
- Quiet IRCv3 capabilities when the server advertises them: `multi-prefix`, `chghost`, `cap-notify`, and `echo-message`.
- IRCv3 `BATCH` open and close. The `BATCH` line itself is swallowed; unknown batch types still pass inner messages through.

### Changed

- Consecutive messages from the same nick in the same minute hide the repeated avatar, name, and timestamp.
- Consecutive join, part, quit, and nick events collapse onto one transcript line. Kick and mode stay on their own rows.
- Each conversation transcript is capped at 2000 messages, oldest first out. `/clear` still empties the buffer.
- Inbound lines may exceed 512 bytes. Outbound stays at 512. A line that is still too long prints a named preview on Status.
- Event rows and the topic strip leftover mIRC codes the same way chat bodies do.
- Version lives in `version.pri` for `--version`, CTCP `VERSION`, tests, and packaging.

### Fixed

- `/msg` does not open a new direct message, including when the server echoes the line back with `echo-message`.
- CTCP requests no longer appear in conversation models; they go to Status.
- PRIVMSG targets that are empty, colon-prefixed, or contain whitespace or control characters are rejected.
- Away state, connection errors, command errors, drafts, passwords, and Status slash commands stay scoped to the focused network.
- Local IPC is same-user only, 64KiB per line, and bounded on client lifecycle and command responses. Dash-prefixed send text works. Raise does not fire twice.
- Ctrl+F jumps to the match instead of resticking the transcript to the bottom.
- GCC 16 QChar SFINAE warnings no longer fail the app build.

## [0.1.0] - 2026-09-07

First public release: a simple IRC client for Omarchy.

- Connect sheet with a persisted network profile, TLS by default, and no saved password.
- Live session through `IrcController`, plus `--mock` for the bundled prototype window.
- Status console, member list with PREFIX ranks, away on the identity footer, and IRCv3 typing.
- Keyboard map, slash-command complete, selectable transcript, and follow-unseen.
- qmake Unix install tree and a GitHub Releases pacman repository.

[Unreleased]: https://github.com/fredimachado/omairc/compare/v1.13.0...HEAD
[1.13.0]: https://github.com/fredimachado/omairc/compare/v1.12.0...v1.13.0
[1.12.0]: https://github.com/fredimachado/omairc/compare/v1.11.1...v1.12.0
[1.11.1]: https://github.com/fredimachado/omairc/compare/v1.11.0...v1.11.1
[1.11.0]: https://github.com/fredimachado/omairc/compare/v1.11.0rc2...v1.11.0
[1.11.0rc2]: https://github.com/fredimachado/omairc/compare/v1.11.0rc1...v1.11.0rc2
[1.11.0rc1]: https://github.com/fredimachado/omairc/compare/v1.10.3...v1.11.0rc1
[1.10.3]: https://github.com/fredimachado/omairc/compare/v1.10.2...v1.10.3
[1.10.2]: https://github.com/fredimachado/omairc/compare/v1.10.1...v1.10.2
[1.10.1]: https://github.com/fredimachado/omairc/compare/v1.10.0...v1.10.1
[1.10.0]: https://github.com/fredimachado/omairc/compare/v1.0.7...v1.10.0
[1.0.7]: https://github.com/fredimachado/omairc/compare/v1.0.6...v1.0.7
[1.0.6]: https://github.com/fredimachado/omairc/compare/v1.0.5...v1.0.6
[1.0.5]: https://github.com/fredimachado/omairc/compare/v1.0.4...v1.0.5
[1.0.4]: https://github.com/fredimachado/omairc/compare/v1.0.3...v1.0.4
[1.0.3]: https://github.com/fredimachado/omairc/compare/v1.0.2...v1.0.3
[1.0.2]: https://github.com/fredimachado/omairc/compare/v1.0.1...v1.0.2
[1.0.1]: https://github.com/fredimachado/omairc/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/fredimachado/omairc/compare/v0.9.1...v1.0.0
[0.9.1]: https://github.com/fredimachado/omairc/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/fredimachado/omairc/compare/v0.8.3...v0.9.0
[0.8.3]: https://github.com/fredimachado/omairc/compare/v0.8.2...v0.8.3
[0.8.2]: https://github.com/fredimachado/omairc/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/fredimachado/omairc/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/fredimachado/omairc/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/fredimachado/omairc/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/fredimachado/omairc/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/fredimachado/omairc/compare/v0.4.0...v0.5.0

[0.4.0]: https://github.com/fredimachado/omairc/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/fredimachado/omairc/compare/v0.3.0alpha...v0.3.0
[0.3.0alpha]: https://github.com/fredimachado/omairc/compare/v0.2.0...v0.3.0alpha
[0.2.0]: https://github.com/fredimachado/omairc/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/fredimachado/omairc/releases/tag/v0.1.0

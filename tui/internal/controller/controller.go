package controller

import (
	"slices"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/fredimachado/omairc/tui/internal/irc"
	"github.com/fredimachado/omairc/tui/internal/session"
	"github.com/fredimachado/omairc/tui/internal/storage"
)

// Controller is the Go.
// owns the sessions, the event reducer, the selection, and the cached
// snapshots. See doc.go for scope and seams.go for the deferred behaviour.
// The shell goroutine (Model.Update / Model.View, which hold Lock) and the
// session read loops (handler methods, which lock internally) share this
// state. See lock.go.
type Controller struct {
	mu          sync.Mutex
	lockOwner   uint64
	lockDepth   int
	afterUnlock []func()

	clock session.Clock

	manager       *session.Manager
	reducer       *irc.EventReducer
	statusConsole *StatusConsole
	inbox         *irc.Inbox

	// transcriptRoot is where the on-disk conversation logs live, or "" when
	// this controller keeps none. The history search reads it.
	transcriptRoot string

	currentNicks map[string]string
	lastErrors   map[string]string
	capabilities map[string]irc.CapabilitySet

	selected         *irc.ConversationKey
	selectedTarget   string
	consoleNetworkID string
	// consoleOpen is the raw Status-console model flag, mirroring
	// IrcStatusConsole::isOpen. It is not the surface the transcript shows:
	// ConsoleOpen derives that the way `client/src/ui/shell`'s consoleVisible does
	// so a cleared selection falls back to Status. Only the two callers that
	// mirror Qt's m_console.isOpen reads (FocusedNetworkID and the /join
	// dispatch surface) want the raw flag; they ask StatusConsoleOpen.
	consoleOpen  bool
	networkOrder []string
	// networkCollapsed holds the sidebar collapse state. Collapse/reorder
	// state lives on the controller (mirroring the Qt IrcConnection home)
	// because the sidebar reads NetworkOrder/Conversations, not
	// connection.Networks.
	networkCollapsed map[string]bool
	// storedProfileIDs caches settings ChildGroups for "networks". Refresh it
	// after preferences load and whenever the connection roster persists a
	// profile change, so render paths never parse the ini.
	storedProfileIDs []string
	// bouncers holds the networks behind each bouncer profile, in the bouncer's
	// order. goneBouncerNetworks names the ones dropped since.
	bouncers            map[string][]bouncerChild
	goneBouncerNetworks map[string]bool
	connectionStatus    string

	// Slash subsystems and their stores. commands, replies, monitor
	// and autoaway own their decisions; the controller owns the side effects.
	ignores         *IgnoreStore
	mutes           *MuteStore
	highlights      *HighlightStore
	monitors        *MonitorStore
	avatars         *AvatarStore
	prefs           *Preferences
	membershipNoise irc.MembershipNoise
	colorPalette    irc.ColorPaletteID

	// Persistence. New starts ephemeral so unit tests never touch the
	// user's config; the shell opts in with SetEphemeral(false) and then loads
	// the persisted stores and preferences.
	ephemeral           bool
	openDirects         *storage.OpenDirectStore
	closed              *storage.ClosedConversationStore
	playbackTimes       *storage.PlaybackTimeStore
	scrollPlaces        *storage.ScrollPlaceStore
	drafts              *storage.DraftStore
	playback            *PlaybackCoordinator
	openDirectsMotdSeen map[string]bool

	commands     *CommandDispatcher
	replies      *ReplyRouter
	monitor      *MonitorCoordinator
	autoaway     *AutoawayRuntime
	channelLists *ChannelListRequest
	channelList  *ChannelListModel

	channelListOpen bool
	unawaySent      map[string]bool
	typingTarget    string

	conversationEpoch int
	peerMetadataEpoch int
	peerAccountEpoch  int
	// coalesceMemberRow skips one member-row rebuild when the next event in
	// the same IRC line repaints that nick. A WHO reply is away, then nick
	// facts, and the row should rebuild once with both.
	coalesceMemberRow bool

	conversations []ConversationSnapshot
	messages      []MessageSnapshot
	members       []MemberSnapshot

	// OnMentionArrived is called for each mention the reducer hands up. It is
	// nil-able; the shell wires the inbox and notifications.
	OnMentionArrived func(author, body, networkID, target, msgid string)
	// OnFileLink is called from the upload goroutine when a file upload
	// finishes. It must not touch the controller. The shell turns it into a
	// message on the Update goroutine. Nil-able.
	OnFileLink     func(url, message string)
	fileUploadBusy bool
	// OnInboxChanged fires when the session waiting list changes: an arrival
	// was appended, or a row was consumed/dismissed/purged. It is the UI's
	// re-render wake-up. It is nil-able.
	OnInboxChanged func()
	// OnAvatarURLChanged fires when the standing avatar URL for a network
	// moves. Nil-able; the shell wires it to the profile store.
	OnAvatarURLChanged func(networkID, url string)
	// OnAutojoinChanged fires when a network's autojoin list changes.
	// Nil-able; the shell wires it to the profile store.
	OnAutojoinChanged func(networkID string, channels []string, keys map[string]string)
	// OnBouncerNetworksChanged fires when a bouncer lists its networks or
	// changes the list. Nil-able; the shell wires it to the connection roster.
	OnBouncerNetworksChanged func(networkID string, networks []irc.BouncerNetwork)
	// OnBouncerEditFinished fires when a change sent with EditBouncer ended:
	// netID is the changed network, or reason says why nothing changed.
	// Nil-able; the shell wires it to the connection roster.
	OnBouncerEditFinished func(networkID, netID, reason string)
	// OnMonitorArrived is called for each MONITOR presence change the monitor
	// coordinator reports. It is nil-able; the shell owns the inbox append and
	// the desktop notification.
	OnMonitorArrived func(networkID, display, body string, newlyOnline bool)
	// OnSelectionChanged fires when the selected conversation, the focused
	// network, or the Status surface changes.
	OnSelectionChanged func()
	// OnStatusChanged fires when a connection state, last error, or self-away
	// fact that the identity footer reads changes.
	OnStatusChanged func()
	// OnCapabilitiesChanged fires when the negotiated capability set changes or
	// the selection moves to a network with a different set.
	OnCapabilitiesChanged func()
	viewport              readMarkerViewport
	readMarkers           readMarkerState

	// OnViewChanged fires whenever Publish dirtied a view surface, so the shell
	// re-renders. Publish runs on both the Update goroutine and session
	// goroutines; the shell must coalesce this wake-up rather than call Send
	// synchronously, the same rule as the selection and status callbacks. It
	// carries no payload: the shell re-reads the snapshots. Nil-able.
	OnViewChanged func()
}

// New returns an empty controller with a real clock, an empty reducer, and an
// empty default-capacity Status console.
func New() *Controller {
	c := &Controller{
		clock:            session.RealClock{},
		manager:          session.NewManager(),
		reducer:          irc.NewEventReducer(),
		statusConsole:    NewStatusConsole(0),
		inbox:            irc.NewInbox(),
		currentNicks:     make(map[string]string),
		lastErrors:       make(map[string]string),
		capabilities:     make(map[string]irc.CapabilitySet),
		networkCollapsed: make(map[string]bool),
		bouncers:         make(map[string][]bouncerChild),

		goneBouncerNetworks: make(map[string]bool),

		connectionStatus: "Offline",
		ephemeral:        true,
	}
	// IrcEventReducer starts with the window treated as active
	// (`client/src/irc/reducer.rs`). NewEventReducer leaves the Go field at
	// its zero value, so the controller restores the Qt default here.
	c.reducer.SetWindowActive(true)
	c.viewport = readMarkerViewport{Focused: true, FollowEnd: true}
	c.readMarkers = newReadMarkerState()
	c.openDirectsMotdSeen = make(map[string]bool)
	c.openDirects = storage.NewOpenDirectStore()
	c.openDirects.SetEphemeral(true)
	c.closed = storage.NewClosedConversationStore()
	c.closed.SetEphemeral(true)
	c.reducer.SetClosedPersistence(c.persistClosed, c.containsClosed)
	c.playbackTimes = storage.NewPlaybackTimeStore()
	c.playbackTimes.SetEphemeral(true)
	c.scrollPlaces = storage.NewScrollPlaceStore()
	c.scrollPlaces.SetEphemeral(true)
	c.drafts = storage.NewDraftStore()
	c.playback = NewPlaybackCoordinator(c.playbackTimes, c.reducer)
	// New starts ephemeral, like the Qt constructor before the shell opts in
	// (`client/src/controller/persistence.rs`): no transcript log until asked.
	c.reducer.SetConversationLog(nil)
	c.initSlashSubsystems()
	return c
}

// Controller implements the session event receiver; AddSession wires it.
var _ session.Handler = (*Controller)(nil)

// SetClock installs the clock the controller reads for event timestamps and
// typing expiry. A nil clock restores the real clock.
func (c *Controller) SetClock(clock session.Clock) {
	if clock == nil {
		clock = session.RealClock{}
	}
	c.clock = clock
	c.rebindClocks()
}

func (c *Controller) now() time.Time {
	if c.clock == nil {
		return time.Time{}
	}
	return c.clock.Now()
}

// displayLocation is the zone every displayed clock is read the clock's own
// location, which is the system local zone for the real clock. The reducer keeps
// a parsed server-time tag in UTC (translator.go's ircServerTimeOf), so the zone
// has to be applied before a row's HH:mm is rendered or compared. Qt localizes
// the same way, with QDateTime::toLocalTime in MessageListModel::displayTime and
// with new Date in `client/src/ui/shell`'s currentTranscriptMinute.
func (c *Controller) displayLocation() *time.Location {
	if now := c.now(); !now.IsZero() {
		return now.Location()
	}
	return time.Local
}

// Group and key names match `client/src/storage/preferences.rs` so
// the desktop client and the terminal client share one INI section.
const (
	preferencesGroup             = "preferences"
	reopenDirectMessagesKey      = "reopenDirectMessages"
	loadPeerAvatarsKey           = "loadPeerAvatars"
	openConversationsAtUnreadKey = "openConversationsAtUnread"
	showIrcColorsKey             = "showIrcColors"
	membershipNoiseKey           = "membershipNoise"
	colorPaletteKey              = "colorPalette"
	networkOrderKey              = "networkOrder"
	collapsedNetworksKey         = "collapsedNetworks"
	autoawayEnabledKey           = "autoawayEnabled"
	autoawayTimeoutKey           = "autoawayTimeoutSeconds"
	autoawayReasonKey            = "autoawayDefaultReason"
)

// SetEphemeral turns disk persistence on/off. New starts ephemeral so unit
// tests never touch the user's config; the shell opts in. Rust uses
// `Backing` / `Controller::new_user` (`client/src/controller/persistence.rs`).
func (c *Controller) SetEphemeral(ephemeral bool) {
	c.ephemeral = ephemeral
	if ephemeral {
		c.reducer.SetConversationLog(nil)
	}
	c.openDirects.SetEphemeral(ephemeral)
	c.closed.SetEphemeral(ephemeral)
	c.playbackTimes.SetEphemeral(ephemeral)
	c.scrollPlaces.SetEphemeral(ephemeral)
	c.drafts.SetEphemeral(ephemeral)
	if !ephemeral {
		c.drafts.Load(c.now())
	}
	c.autoaway.SetEphemeral(ephemeral)
}

// AttachSTSDisk installs the shared durable STS policy cache beside the
// settings file. An empty path is a no-op. Demo and unit tests stay
// ephemeral and never call this.
func (c *Controller) AttachSTSDisk(path string) {
	c.manager.AttachSTSDisk(path)
}

// Shutdown stops every live session. Ctrl+Q, SIGHUP, and other tea.Quit paths
// reach here from run's deferred call so STS expiry is refreshed before the
// process exits (stopLocked), instead of leaving connect-time + duration on
// disk.
func (c *Controller) Shutdown() {
	if c == nil {
		return
	}
	c.manager.StopAll()
}

// SetConversationLog wires the reducer's transcript log.
func (c *Controller) SetConversationLog(log irc.ConversationLog) {
	c.reducer.SetConversationLog(log)
	// The history search reads the same logs from a worker, so it needs the
	// root. A log with no root on disk (a test double) leaves it empty.
	c.transcriptRoot = ""
	if rooted, ok := log.(interface{ Root() string }); ok {
		c.transcriptRoot = rooted.Root()
	}
}

// SetOpenDirectStore installs the persisted open-direct store, mapping nil to
// an ephemeral in-memory store.
func (c *Controller) SetOpenDirectStore(store *storage.OpenDirectStore) {
	if store == nil {
		store = storage.NewOpenDirectStore()
		store.SetEphemeral(true)
	}
	c.openDirects = store
}

// SetPlaybackTimeStore installs the persisted playback-time store, mapping nil
// to an ephemeral in-memory store. The playback coordinator reads the same
// pointer, so it is re-pointed here.
func (c *Controller) SetPlaybackTimeStore(store *storage.PlaybackTimeStore) {
	if store == nil {
		store = storage.NewPlaybackTimeStore()
		store.SetEphemeral(true)
	}
	c.playbackTimes = store
	if c.playback != nil {
		c.playback.times = store
	}
}

// LoadStoredPreferences reads the preferences group into c.prefs and restores
// the sidebar order, collapse set, and /autoaway settings. It is a no-op when
// ephemeral. It mirrors load_storedPreferences / preference_store.autoaway
// (`client/src/controller/persistence.rs`).
func (c *Controller) LoadStoredPreferences() {
	if c.ephemeral {
		return
	}
	settings := storage.OpenSettings("")
	c.prefs.SetEnabled(irc.PrefDirects, settings.Bool(preferencesGroup, reopenDirectMessagesKey, true))
	c.prefs.SetEnabled(irc.PrefAvatars, settings.Bool(preferencesGroup, loadPeerAvatarsKey, true))
	c.prefs.SetEnabled(irc.PrefUnread, settings.Bool(preferencesGroup, openConversationsAtUnreadKey, true))
	c.prefs.SetEnabled(irc.PrefColors, settings.Bool(preferencesGroup, showIrcColorsKey, true))
	if noise, ok := irc.ParseMembershipNoise(settings.Value(preferencesGroup, membershipNoiseKey)); ok {
		c.membershipNoise = noise
	}
	c.reducer.SetMembershipNoise(c.membershipNoise)
	if id, ok := irc.ParseColorPalette(settings.Value(preferencesGroup, colorPaletteKey)); ok {
		c.colorPalette = id
	}
	c.loadStoredNetworkOrder(settings)
	c.refreshStoredProfileIDsLocked(settings)
	c.autoaway.LoadStored()
}

// savePreferenceBool persists one preferences-group bool with the fail-closed
// probe from preferenceIniRefusesWrite: a malformed or unwritable ini is left
// alone instead of being rebuilt from the in-process cache.
func savePreferenceBool(key string, enabled bool) {
	settings := storage.OpenSettings("")
	if settings.WriteBlocked() != storage.StatusWritten {
		return
	}
	settings.SetBool(preferencesGroup, key, enabled)
	settings.Sync()
}

func savePreferenceValue(key, value string) {
	settings := storage.OpenSettings("")
	if settings.WriteBlocked() != storage.StatusWritten {
		return
	}
	settings.SetValue(preferencesGroup, key, value)
	settings.Sync()
}

// savePreferenceList persists one preferences-group string list. It shares the
// fail-closed probe. Settings.Sync already skips identical bytes, so there is
// no equality pre-check here: an on-disk `@Invalid()` empty list must still
// reach RemoveKey (mirrors the desktop PreferenceStore::save_list path).
func savePreferenceList(key string, value []string) {
	settings := storage.OpenSettings("")
	if settings.WriteBlocked() != storage.StatusWritten {
		return
	}
	writePreferenceList(settings, key, value)
	settings.Sync()
}

func writePreferenceList(settings *storage.Settings, key string, value []string) {
	if len(value) == 0 {
		settings.RemoveKey(preferencesGroup, key)
	} else {
		settings.SetStringList(preferencesGroup, key, value)
	}
}

// ReopenDirects reports whether direct messages reopen at startup.
func (c *Controller) ReopenDirects() bool { return c.prefs.Enabled(irc.PrefDirects) }

// ShowAvatars reports whether peer avatars are shown.
func (c *Controller) ShowAvatars() bool { return c.prefs.Enabled(irc.PrefAvatars) }

// OpenAtUnread reports whether conversations open at their unread start.
func (c *Controller) OpenAtUnread() bool { return c.prefs.Enabled(irc.PrefUnread) }

// ShowIrcColors reports whether mIRC foreground and background colors paint.
func (c *Controller) ShowIrcColors() bool { return c.prefs.Enabled(irc.PrefColors) }

// SetReopenDirects stores the reopen-directs toggle, persists it unless
// ephemeral, and restores the open directs of every registered network when it
// turns back on. It mirrors IrcController::setReopenDirectMessages
// (`client/src/controller/persistence.rs`).
func (c *Controller) SetReopenDirects(enabled bool) {
	if c.ReopenDirects() == enabled {
		return
	}
	c.prefs.SetEnabled(irc.PrefDirects, enabled)
	if !c.ephemeral {
		savePreferenceBool(reopenDirectMessagesKey, enabled)
	}
	if !enabled {
		return
	}
	for _, networkID := range c.manager.NetworkIDs() {
		if s := c.manager.Find(networkID); s != nil && s.State() == session.StateRegistered {
			c.restoreOpenDirects(networkID)
		}
	}
}

// SetShowAvatars stores the avatar toggle and persists it unless ephemeral.
func (c *Controller) SetShowAvatars(enabled bool) {
	if c.ShowAvatars() == enabled {
		return
	}
	c.prefs.SetEnabled(irc.PrefAvatars, enabled)
	if !c.ephemeral {
		savePreferenceBool(loadPeerAvatarsKey, enabled)
	}
}

// SetOpenAtUnread stores the open-at-unread toggle and persists it unless
// ephemeral.
func (c *Controller) SetOpenAtUnread(enabled bool) {
	if c.OpenAtUnread() == enabled {
		return
	}
	c.prefs.SetEnabled(irc.PrefUnread, enabled)
	if !c.ephemeral {
		savePreferenceBool(openConversationsAtUnreadKey, enabled)
	}
}

// SetShowIrcColors stores the mIRC-colors toggle, persists it unless ephemeral,
// and publishes a Messages refresh so stored bodies repaint without changing
// contents. Palette stays independent.
func (c *Controller) SetShowIrcColors(enabled bool) {
	if c.ShowIrcColors() == enabled {
		return
	}
	c.prefs.SetEnabled(irc.PrefColors, enabled)
	if !c.ephemeral {
		savePreferenceBool(showIrcColorsKey, enabled)
	}
	c.Publish(irc.ViewNotify{Messages: true})
}

// PrefEnabled maps one /pref toggle to its getter. The Rust `/pref` write path
// is `set_preference` in `client/src/controller/commanddispatcher.rs`, with
// side effects in `after_preference_change` (`client/src/controller/persistence.rs`).
func (c *Controller) PrefEnabled(name irc.PrefName) bool {
	switch name {
	case irc.PrefDirects:
		return c.ReopenDirects()
	case irc.PrefAvatars:
		return c.ShowAvatars()
	case irc.PrefUnread:
		return c.OpenAtUnread()
	case irc.PrefColors:
		return c.ShowIrcColors()
	case irc.PrefJoins, irc.PrefPalette:
		return false
	}
	return false
}

// MembershipNoise reports how join, part, quit, and nick lines are shown.
func (c *Controller) MembershipNoise() irc.MembershipNoise {
	return c.membershipNoise
}

// SetMembershipNoise stores the membership-noise setting and applies it to
// later lines. Lines already on screen stay as they are.
func (c *Controller) SetMembershipNoise(noise irc.MembershipNoise) {
	if c.membershipNoise == noise {
		return
	}
	c.membershipNoise = noise
	c.reducer.SetMembershipNoise(noise)
	if !c.ephemeral {
		savePreferenceValue(membershipNoiseKey, irc.MembershipNoiseToken(noise))
	}
}

// ColorPalette reports the nick and network-icon color set.
func (c *Controller) ColorPalette() irc.ColorPaletteID {
	return c.colorPalette
}

// SetColorPalette stores the color-palette setting and persists it unless
// ephemeral. The shell refreshes Styles.NickPalette on the next NotifyMsg.
func (c *Controller) SetColorPalette(id irc.ColorPaletteID) {
	if c.colorPalette == id {
		return
	}
	c.colorPalette = id
	if !c.ephemeral {
		savePreferenceValue(colorPaletteKey, irc.ColorPaletteToken(id))
	}
	c.Publish(irc.ViewNotify{
		Conversations: true,
		Messages:      true,
		Members:       irc.MemberSurfaceReset,
	})
}

// PrefApply maps one /pref toggle to its setter. The Rust `/pref` write path
// is `set_preference` in `client/src/controller/commanddispatcher.rs`, with
// side effects in `after_preference_change` (`client/src/controller/persistence.rs`).
func (c *Controller) PrefApply(name irc.PrefName, enabled bool) {
	switch name {
	case irc.PrefDirects:
		c.SetReopenDirects(enabled)
	case irc.PrefAvatars:
		c.SetShowAvatars(enabled)
	case irc.PrefUnread:
		c.SetOpenAtUnread(enabled)
	case irc.PrefColors:
		c.SetShowIrcColors(enabled)
	case irc.PrefJoins, irc.PrefPalette:
	}
}

// loadStoredNetworkOrder restores networkOrder and networkCollapsed from the
// preferences group. The on-disk lists are kept verbatim; display filtering
// happens in NetworkOrder and IsNetworkCollapsed. It mirrors
// preference_store.network_order / collapsed_networks
// (`client/src/controller/persistence.rs`).
func (c *Controller) loadStoredNetworkOrder(settings *storage.Settings) {
	seen := make(map[string]bool)
	order := make([]string, 0, len(settings.StringList(preferencesGroup, networkOrderKey)))
	for _, id := range settings.StringList(preferencesGroup, networkOrderKey) {
		if id == "" || seen[id] {
			continue
		}
		seen[id] = true
		order = append(order, id)
	}
	c.networkOrder = order

	collapsed := make(map[string]bool)
	for _, id := range settings.StringList(preferencesGroup, collapsedNetworksKey) {
		if id != "" {
			collapsed[id] = true
		}
	}
	c.networkCollapsed = collapsed
}

const storedNetworksGroup = "networks"

// RefreshStoredProfileIDs reloads the cached saved-profile id list from disk.
// It is a no-op when ephemeral. Call after the profile store changes.
func (c *Controller) RefreshStoredProfileIDs() {
	if c.ephemeral {
		return
	}
	settings := storage.OpenSettings("")
	c.lock()
	c.refreshStoredProfileIDsLocked(settings)
	c.unlock()
}

func (c *Controller) refreshStoredProfileIDsLocked(settings *storage.Settings) {
	if c.ephemeral {
		c.storedProfileIDs = nil
		return
	}
	c.storedProfileIDs = settings.ChildGroups(storedNetworksGroup)
}

func (c *Controller) knownNetworkIDSet() map[string]struct{} {
	set := make(map[string]struct{})
	add := func(id string) {
		if id == "" {
			return
		}
		set[id] = struct{}{}
	}
	for _, id := range c.manager.NetworkIDs() {
		add(id)
	}
	for id := range c.lastErrors {
		add(id)
	}
	if c.statusConsole != nil {
		for id := range c.statusConsole.lines {
			add(id)
		}
	}
	for _, id := range c.storedProfileIDs {
		add(id)
	}
	for _, children := range c.bouncers {
		for _, child := range children {
			add(child.networkID)
		}
	}
	return set
}

// knownNetworkIDs returns every network the sidebar may list: registered
// sessions, saved profiles, Status console traffic, and recorded errors. It
// mirrors Controller::known_network_ids (`client/src/controller/networks.rs`).
func (c *Controller) knownNetworkIDs() []string {
	set := c.knownNetworkIDSet()
	ids := make([]string, 0, len(set))
	for id := range set {
		ids = append(ids, id)
	}
	sort.Strings(ids)
	return ids
}

func (c *Controller) isKnownNetwork(networkID string) bool {
	if networkID == "" {
		return false
	}
	if c.manager.Find(networkID) != nil {
		return true
	}
	if _, ok := c.lastErrors[networkID]; ok {
		return true
	}
	if c.statusConsole != nil {
		if lines, ok := c.statusConsole.lines[networkID]; ok && len(lines) > 0 {
			return true
		}
	}
	return c.isStoredNetwork(networkID) || c.isBouncerChild(networkID)
}

func (c *Controller) isStoredNetwork(networkID string) bool {
	if networkID == "" {
		return false
	}
	_, ok := slices.BinarySearch(c.storedProfileIDs, networkID)
	return ok
}

func (c *Controller) isMovableNetwork(networkID string) bool {
	if c.isBouncerChild(networkID) {
		return false
	}
	if c.isStoredNetwork(networkID) {
		return true
	}
	// Ephemeral shells (demo and unit tests) have no saved profiles; live
	// sessions may still reorder in memory without persisting draft ids.
	if c.ephemeral && c.manager.Find(networkID) != nil {
		return true
	}
	return false
}

// Reducer returns the event reducer the controller folds into.
func (c *Controller) Reducer() *irc.EventReducer {
	return c.reducer
}

// Console returns the per-network Status console.
func (c *Controller) Console() *StatusConsole {
	return c.statusConsole
}

// ConversationEpoch increments whenever the conversation list snapshot is
// rebuilt.
func (c *Controller) ConversationEpoch() int { return c.conversationEpoch }

// PeerMetadataEpoch increments whenever peer metadata changes.
func (c *Controller) PeerMetadataEpoch() int { return c.peerMetadataEpoch }

// PeerAccountEpoch increments whenever an account fact moves.
func (c *Controller) PeerAccountEpoch() int { return c.peerAccountEpoch }

// Session returns the live session for networkID, or nil.
func (c *Controller) Session(networkID string) *session.Session {
	return c.manager.Find(networkID)
}

// NetworkIDs returns every registered network id, sorted.
func (c *Controller) NetworkIDs() []string {
	return c.manager.NetworkIDs()
}

// NetworkOrder returns the network ids in display order: the recorded order
// first (keeping only known networks), then any other known network in stable
// id order. The networks behind a bouncer always follow it, in the bouncer's
// order.
func (c *Controller) NetworkOrder() []string {
	knownSet := c.knownNetworkIDSet()
	if len(c.networkOrder) == 0 {
		known := make([]string, 0, len(knownSet))
		for id := range knownSet {
			known = append(known, id)
		}
		sort.Strings(known)
		return c.withBouncerNetworks(known)
	}
	seen := make(map[string]bool, len(knownSet))
	order := make([]string, 0, len(knownSet))
	for _, id := range c.networkOrder {
		if seen[id] {
			continue
		}
		if _, ok := knownSet[id]; !ok {
			continue
		}
		seen[id] = true
		order = append(order, id)
	}
	known := make([]string, 0, len(knownSet))
	for id := range knownSet {
		known = append(known, id)
	}
	sort.Strings(known)
	for _, id := range known {
		if seen[id] {
			continue
		}
		seen[id] = true
		order = append(order, id)
	}
	return c.withBouncerNetworks(order)
}

// StateChanged refreshes the focused connection status. A non-Registered
// transition also tells the playback coordinator that the connection ended, so
// a reconnect replays as if it never happened. It mirrors
// `handle_session_event` for `SessionEvent::StateChanged` in
func (c *Controller) StateChanged(networkID string, state session.SessionState) {
	c.lock()
	defer c.unlock()
	if networkID != "" && state != session.StateRegistered {
		c.playback.OnLeftRegistration(networkID)
	}
	c.refreshConnectionStatus()
}

// ErrorOccurred records the last error for the network and notifies.
func (c *Controller) ErrorOccurred(networkID string, kind session.ErrorKind, message string) {
	c.lock()
	defer c.unlock()
	if c.bouncerNetworkGone(networkID) {
		return
	}
	c.setLastError(networkID, message)
	c.notifyStatusChanged()
}

// Registered resets the network's features, records the assigned nick, and
// folds the welcome into the reducer. It mirrors `on_registered` in
func (c *Controller) Registered(networkID string) {
	c.lock()
	defer c.unlock()
	if c.bouncerNetworkGone(networkID) {
		return
	}
	c.setLastError(networkID, "")
	s := c.manager.Find(networkID)
	if s != nil {
		c.playback.OnRegistered(networkID, s.AutojoinChannels())
	}
	nick := c.currentNicks[networkID]
	if s != nil {
		nick = s.Nick()
		c.currentNicks[networkID] = nick
	}
	c.reducer.SetServerFeatures(networkID, irc.NewServerFeatures())
	c.Apply(irc.WelcomeEvent{NetworkID: networkID, CurrentNick: nick})
	if s != nil {
		c.autoaway.OnSessionRegistered(s)
	}
	// A fresh registration forgets the previous connection's MOTD latch so the
	// next 376/422 restores open directs again.
	delete(c.openDirectsMotdSeen, networkID)
	c.refreshConnectionStatus()
}

// ReconnectScheduled refreshes the status text. The backoff itself is the
// session's.
func (c *Controller) ReconnectScheduled(networkID string, delayMs, attempt int) {
	c.lock()
	defer c.unlock()
	c.refreshConnectionStatus()
}

// MessageReceived translates and folds one inbound line.
func (c *Controller) MessageReceived(networkID string, message irc.Message) {
	c.lock()
	defer c.unlock()
	if c.bouncerNetworkGone(networkID) {
		return
	}
	c.handleMessage(networkID, message)
}

// HistoryBatchReceived replays one history batch into the reducer. A bouncer
// playback batch is trimmed against the registration stamp first. A TARGETS
// answer discovers directs instead of splicing lines. It mirrors
// IrcController::handleHistoryBatch (`client/src/controller/history.rs`).
func (c *Controller) HistoryBatchReceived(networkID string, batch irc.HistoryBatch) {
	c.lock()
	defer c.unlock()
	if c.bouncerNetworkGone(networkID) {
		return
	}
	if batch.Kind == irc.HistoryTargets {
		s := c.manager.Find(networkID)
		features := c.reducer.ServerFeatures(networkID)
		mapping := features.CaseMapping()
		created := c.playback.NoteDiscoveredTargets(
			s,
			batch.Targets,
			c.currentNicks[networkID],
			c.openDirects.Listed(networkID, mapping),
			c.openDirects.DismissedListed(networkID, mapping),
			func(target string) bool {
				return c.persistableDirectTarget(networkID, target)
			},
		)
		if s != nil {
			c.playback.NoteTargetsPage(s, batch.Targets, batch.HistoryEnded, s.HistoryLimit())
		}
		if created > 0 {
			c.reloadModels()
		}
		return
	}
	if batch.AfterRequest && len(batch.Lines) == 0 {
		c.dropEmptyDiscoveredDirect(networkID, batch.Target)
	}
	features := c.reducer.ServerFeatures(networkID)
	historyNick := c.currentNicks[networkID]
	event, ok := irc.TranslateHistory(networkID, historyNick, features, batch, c.now(),
		func(channel, sender string) (string, bool) {
			return c.reducer.JoinedMemberChannel(networkID, channel, sender)
		})
	if !ok {
		return
	}
	if event.Kind == irc.HistoryBouncerPlayback {
		c.playback.TrimBouncerBatch(networkID, &event)
		if len(event.Lines) == 0 {
			return
		}
	}
	c.Apply(event)
}

// ChatHistoryRequestFinished clears browse flags when a BEFORE request ends
// without a delivered batch.
func (c *Controller) ChatHistoryRequestFinished(networkID, target string, failed bool, before bool) {
	c.lock()
	defer c.unlock()
	if !failed || !before {
		return
	}
	c.reducer.ClearHistoryPageCapTail(c.reducer.ConversationKey(networkID, target))
}

// ChatHistoryFailed retries one failed TARGETS query and drops a discovered
// direct whose AFTER came back empty or failed. It mirrors
// IrcController::handleChatHistoryFailed.
func (c *Controller) ChatHistoryFailed(networkID, subcommand, target string) {
	c.lock()
	defer c.unlock()
	if strings.EqualFold(subcommand, "TARGETS") {
		if !c.playback.RetryTargets(networkID) {
			return
		}
		if s := c.manager.Find(networkID); s != nil {
			c.requestChatHistoryCatchUp(s)
		}
		return
	}
	if strings.EqualFold(subcommand, "AFTER") {
		c.dropEmptyDiscoveredDirect(networkID, target)
	}
}

func (c *Controller) dropEmptyDiscoveredDirect(networkID, target string) {
	if !c.playback.WasDiscovered(networkID, target) {
		return
	}
	features := c.reducer.ServerFeatures(networkID)
	mapping := features.CaseMapping()
	for _, nick := range c.openDirects.Listed(networkID, mapping) {
		if mapping.Equals(nick, target) {
			return
		}
	}
	key := c.reducer.ConversationKey(networkID, target)
	conversation := c.reducer.Find(key)
	if conversation == nil || len(conversation.Messages) > 0 {
		return
	}
	c.reducer.DropDirectMessage(key)
	c.reloadModels()
}

// StatusEntry records one classified Status line and routes its correlated
// WHOIS, CTCP, and metadata replies.
func (c *Controller) StatusEntry(entry irc.StatusEntry) {
	c.lock()
	defer c.unlock()
	if c.bouncerNetworkGone(entry.NetworkID()) {
		return
	}
	c.statusConsole.Append(entry)
	c.replies.RouteStatusEntry(entry)
	if entry.Label() == "INVITE" {
		s := c.manager.Find(entry.NetworkID())
		if s == nil {
			return
		}
		pending, ok := s.PendingInvite()
		if !ok {
			return
		}
		c.appendInbox(irc.InboxItem{
			Kind:      irc.InboxInvite,
			Timestamp: c.now(),
			NetworkID: entry.NetworkID(),
			Actor:     pending.Nick,
			Target:    pending.Channel,
			Preview:   entry.Text(),
		})
	}
}

// CapabilitiesChanged stores the set and clears presence/typing facts that a
// dropped capability can no longer maintain. It mirrors IrcController::
// handleCapabilities (`client/src/controller/controller.rs`).
func (c *Controller) CapabilitiesChanged(networkID string, capabilities irc.CapabilitySet) {
	c.lock()
	defer c.unlock()
	if c.bouncerNetworkGone(networkID) {
		return
	}
	c.handleCapabilities(networkID, capabilities)
}

// RequestLabelFinished drops the labeled watch for a finished request.
func (c *Controller) RequestLabelFinished(networkID, requestLabel string) {
	c.lock()
	defer c.unlock()
	c.replies.RequestLabelFinished(networkID, requestLabel)
}

// AutojoinChannelsChanged forwards a session's autojoin edit to the shell's
// profile store. Nil-able, so it stays a no-op without a wired callback.
func (c *Controller) AutojoinChannelsChanged(networkID string, channels []string, keys map[string]string) {
	c.lock()
	defer c.unlock()
	if c.OnAutojoinChanged != nil {
		c.OnAutojoinChanged(networkID, channels, keys)
	}
}

// Apply folds one translated event into the reducer and republishes the
// surfaces it dirtied. It mirrors IrcController::apply
// (`client/src/controller/controller.rs`).
func (c *Controller) Apply(event irc.Event) {
	if event == nil {
		return
	}
	// A redundant account tag never lands: the reducer would re-store the same
	// value and the view would repaint for nothing.
	if account, ok := event.(irc.AccountEvent); ok {
		stored := c.reducer.NickPresence(account.NetworkID, account.Nick)
		// A first `*` is a logout we have not stored yet. A repeat of the
		// same account, including a second logout, still changes nothing.
		if stored.AccountKnown && servicesAccountMatches(stored.Account, account.Account) {
			return
		}
	}
	kind := irc.KindOf(event)
	typingOnly := kind == irc.EventTyping
	selfAwayOnly := kind == irc.EventSelfAway
	welcomeNetwork := ""

	// A welcome re-enters registration: reply watches, auto-away state, and
	// the unaway latch all reset first. It mirrors the welcome branch in
	// IrcController::apply (`client/src/controller/controller.rs`).
	if welcome, ok := event.(irc.WelcomeEvent); ok {
		delete(c.unawaySent, welcome.NetworkID)
		c.autoaway.ForgetNetwork(welcome.NetworkID)
		c.replies.Forget(welcome.NetworkID)
		c.readMarkerForgetNetwork(welcome.NetworkID)
		welcomeNetwork = welcome.NetworkID
	} else if selfAway, ok := event.(irc.SelfAwayEvent); ok {
		delete(c.unawaySent, selfAway.NetworkID)
	}

	reopenNetwork, reopenTarget, reopen := c.otherReopenedDirect(event)
	c.reducer.Apply(event, c.now())
	c.noteKeptReplay()

	if metadata, ok := event.(irc.MemberMetadataEvent); ok {
		c.peerMetadataEpoch++
		c.replies.RouteOwnMetadataReply(metadata.NetworkID, metadata.Nick,
			metadata.Key, metadata.Value)
	} else if _, ok := event.(irc.NickFactsEvent); ok {
		c.peerMetadataEpoch++
	}
	if accountsMoved(kind, event) {
		c.peerAccountEpoch++
	}

	// A NICK moves the persisted open-direct and playback clocks with it. A
	// self-authored line in an existing direct is proof the user engaged the
	// query, so it is remembered for restore. It mirrors IrcController::apply
	// (`client/src/controller/controller.rs`).
	if nick, ok := nickEventOf(event); ok {
		features := c.reducer.ServerFeatures(nick.NetworkID)
		mapping := features.CaseMapping()
		c.openDirects.Rekey(nick.NetworkID, nick.OldNick, nick.NewNick, mapping)
		c.openDirects.RekeyDismissed(nick.NetworkID, nick.OldNick, nick.NewNick, mapping)
		c.closed.Rekey(nick.NetworkID, nick.OldNick, nick.NewNick, mapping)
		c.playbackTimes.Rekey(nick.NetworkID, nick.OldNick, nick.NewNick, mapping)
		c.scrollPlaces.Rekey(nick.NetworkID, nick.OldNick, nick.NewNick, mapping)
		c.playback.Rekey(nick.NetworkID, nick.OldNick, nick.NewNick)
	} else if message, ok := messageEventOf(event); ok {
		c.noteSelfAuthoredDirect(message.Conversation.NetworkID, message.Author, message.Target)
	} else if notice, ok := noticeEventOf(event); ok {
		c.noteSelfAuthoredDirect(notice.Conversation.NetworkID, notice.Author, notice.Target)
	} else if action, ok := actionEventOf(event); ok {
		c.noteSelfAuthoredDirect(action.Conversation.NetworkID, action.Author, action.Target)
	}
	if reopen {
		key := c.reducer.ConversationKey(reopenNetwork, reopenTarget)
		if conversation := c.reducer.Find(key); conversation != nil && !conversation.IsChannel() {
			c.rememberOpenDirect(reopenNetwork, reopenTarget)
		}
	}

	if selfAwayOnly {
		c.Publish(irc.ClassifyViewNotify(event, c.reducer, c.selected))
		return
	}

	// A first conversation claims the selection. The Qt controller reads the
	// reducer's std::map begin, i.e. the (network, normalized target)
	// minimum; Go maps iterate randomly, so pick it explicitly.
	if c.selected == nil && !typingOnly && len(c.reducer.Conversations()) > 0 {
		key, conversation := firstConversation(c.reducer)
		c.selected = &key
		c.selectedTarget = conversation.Target
		c.reducer.MarkSelected(key)
		// Claiming a conversation means the transcript leaves Status, so the
		// console model closes here exactly as it does in selectConversation.
		// The shell opens Status when a profile is applied (before any
		// conversation exists), and a real server's auto-join is what first
		// reaches this branch; without the close the sidebar and member panel
		// would follow the joined channel while the transcript stayed on Status.
		c.consoleOpen = false
		features := c.reducer.ServerFeatures(key.NetworkID)
		if c.reducer.Find(key) != nil && !features.IsChannel(key.NormalizedTarget) {
			c.requestReadMarkerGetWithKey(key, conversation.Target)
		}
	}
	c.adoptReducerSelection()

	releasedStale := c.reducer.ReleaseStaleNamesSync(c.selected, c.now())
	notify := irc.ClassifyViewNotify(event, c.reducer, c.selected)
	if releasedStale {
		notify.Conversations = true
		notify.Messages = true
		notify.Members = irc.MemberSurfaceReset
		notify.Selection = true
	}
	c.Publish(notify)

	if mention, ok := c.reducer.TakeMentionArrival(); ok && c.OnMentionArrived != nil {
		// p.Send blocks until the shell turn finishes. Run it after the
		// outermost unlock so a shell turn waiting on this mutex cannot
		// deadlock against the session goroutine waiting on p.Send.
		fn := c.OnMentionArrived
		c.deferAfterUnlock(func() {
			fn(mention.Author, mention.Body, mention.NetworkID,
				mention.Target, mention.MsgID.Value)
		})
	}
	if welcomeNetwork != "" {
		c.requestReadMarkerGetForSelectedDirect(welcomeNetwork)
	}
	c.publishReadMarker()

	if arrival, ok := c.reducer.TakeInboxArrival(); ok {
		c.appendInbox(irc.InboxItem{
			Kind:      arrival.Kind,
			Timestamp: c.now(),
			NetworkID: arrival.NetworkID,
			Actor:     arrival.Actor,
			Target:    arrival.Target,
			Preview:   arrival.Body,
			MsgID:     arrival.MsgID,
		})
	}
}

// memberRowNick is the normalized nick a member-row notify would repaint.
// Events that reset the panel, or do not touch it, return false.
func memberRowNick(reducer *irc.EventReducer, event irc.Event) (string, bool) {
	switch value := event.(type) {
	case irc.AwayEvent:
		return reducer.ConversationKey(value.NetworkID, value.Nick).NormalizedTarget, true
	case irc.AccountEvent:
		return reducer.ConversationKey(value.NetworkID, value.Nick).NormalizedTarget, true
	case irc.MemberMetadataEvent:
		return reducer.ConversationKey(value.NetworkID, value.Nick).NormalizedTarget, true
	case irc.NickFactsEvent:
		return reducer.ConversationKey(value.NetworkID, value.Nick).NormalizedTarget, true
	default:
		return "", false
	}
}

// Publish is the only place the snapshots refresh. It rebuilds the surfaces a
// notify names and bumps the matching epochs. It mirrors IrcController::publish
// (`client/src/controller/controller.rs`).
func (c *Controller) Publish(notify irc.ViewNotify) {
	if notify.Conversations {
		c.rebuildConversations()
		c.conversationEpoch++
	}
	if notify.Messages {
		c.rebuildMessages()
	}
	if notify.Members != irc.MemberSurfaceNone &&
		!(c.coalesceMemberRow && notify.Members == irc.MemberSurfaceRow) {
		c.rebuildMembers()
	}
	if notify.Selection {
		c.notifySelectionChanged()
	}
	// A typing event repaints the sidebar's typing role. Qt emits
	// typingChanged and calls ConversationListModel::invalidateTyping only
	// when the conversation list was not already reloaded. The Go snapshot
	// materializes that role, so rebuild it here.
	if notify.Typing && !notify.Conversations {
		c.rebuildConversations()
		c.conversationEpoch++
	}
	// Wake the shell for any surface this publish dirtied. The selection
	// status, and capability callbacks above cover their own surfaces, but a
	// chat line or a membership change has no other wake-up: without this the
	// runtime never repaints the transcript or the sidebar for them.
	if notify != (irc.ViewNotify{}) && c.OnViewChanged != nil {
		c.OnViewChanged()
	}
}

// appendInbox stores one arrival stamped with the controller clock, then
// wakes the UI. It mirrors IrcController::appendInbox/syncInbox.
func (c *Controller) appendInbox(item irc.InboxItem) {
	features := c.reducer.ServerFeatures(item.NetworkID)
	c.inbox.Append(item, features.CaseMapping())
	c.notifyInboxChanged()
}

func (c *Controller) notifyInboxChanged() {
	if c.OnInboxChanged != nil {
		c.OnInboxChanged()
	}
}

// InboxCount returns the number of waiting session-inbox rows.
func (c *Controller) InboxCount() int {
	return c.inbox.Count()
}

// InboxItems returns the waiting rows newest first.
func (c *Controller) InboxItems() []InboxSnapshot {
	items := c.inbox.Items()
	rows := make([]InboxSnapshot, 0, len(items))
	for _, item := range items {
		rows = append(rows, InboxSnapshot{
			Kind:      irc.KindName(item.Kind),
			NetworkID: item.NetworkID,
			Actor:     item.Actor,
			Target:    item.Target,
			Preview:   item.Preview,
			MsgID:     item.MsgID.Value,
			Label:     item.Label(),
		})
	}
	return rows
}

// DismissInboxItem drops one waiting row. An out-of-range index is a no-op. It
// mirrors IrcController::dismissInboxItem (inbox consume).
func (c *Controller) DismissInboxItem(index int) {
	if index < 0 || index >= c.inbox.Count() {
		return
	}
	c.inbox.ConsumeAt(index)
	c.notifyInboxChanged()
}

// ActivateInboxItem consumes one waiting row and reveals its target, joining
// an invited channel. An out-of-range index is a no-op. It mirrors
// IrcController::activateInboxItem (inbox activate).
func (c *Controller) ActivateInboxItem(index int) {
	if index < 0 || index >= c.inbox.Count() {
		return
	}
	item := c.inbox.At(index)
	c.inbox.ConsumeAt(index)
	c.notifyInboxChanged()

	switch item.Kind {
	case irc.InboxMention, irc.InboxHighlight, irc.InboxDirect:
		c.RevealConversation(item.NetworkID, item.Target)
	case irc.InboxInvite:
		s := c.manager.Find(item.NetworkID)
		if s == nil {
			break
		}
		features := c.reducer.ServerFeatures(item.NetworkID)
		target, ok := irc.MakeJoinTarget(item.Target, nil, features)
		if !ok {
			break
		}
		key := c.reducer.ConversationKey(item.NetworkID, item.Target)
		wasClosed := c.reducer.Closed(key)
		c.reducer.ClearClosed(key)
		wasCancelled := c.commands.TakeCancelledSelfJoin(key)
		if s.Join(target) {
			c.openJoinedChannel(item.NetworkID, item.Target)
		} else {
			if wasClosed {
				c.reducer.NoteClosed(key)
			}
			if wasCancelled {
				c.commands.NoteCancelled(key)
			}
		}
	case irc.InboxMonitorOnline:
		c.RevealConversation(item.NetworkID, item.Actor)
	case irc.InboxKick:
		c.RevealConversation(item.NetworkID, item.Target)
	}
}

// RevealConversation opens or creates a conversation and selects it, clearing
// any monitor row for a direct message. It mirrors
// IrcController::revealConversation (`client/src/controller/selection.rs`).
func (c *Controller) RevealConversation(networkID, target string) {
	if networkID == "" || target == "" {
		return
	}
	key := c.reducer.ConversationKey(networkID, target)
	if c.reducer.Find(key) == nil {
		if c.reducer.EnsureConversation(key, target, irc.CauseUserOpen) == nil {
			return
		}
		c.rememberOpenDirect(networkID, target)
		c.Publish(irc.ViewNotify{Conversations: true})
	}
	features := c.reducer.ServerFeatures(networkID)
	if !features.IsChannel(key.NormalizedTarget) {
		c.inbox.ConsumeMonitor(networkID, target, features.CaseMapping())
		c.notifyInboxChanged()
	}
	c.SelectConversation(networkID, target)
}

// PlainIrcText strips mIRC colors and formatting control codes, mirroring
// IrcTextFormatter::plainIrcText.
func (c *Controller) PlainIrcText(text string) string {
	return irc.PlainIrcText(text)
}

// adoptReducerSelection pulls a selection the reducer moved on its own (a NICK
// rekey, for example) back into the controller. Nick rekey updates reducer
// selection in `client/src/irc/reducer/handlers.rs`.
func (c *Controller) adoptReducerSelection() {
	key, ok := c.reducer.Selected()
	if !ok {
		return
	}
	c.selected = &key
}

// selectionNotify reloads the sidebar, transcript, and member panel alongside
// the selection, matching the model selects in IrcController::selectConversation.
// ConversationListModel::select calls reload, which repaints every row's
// roles, so the unread and mention counts a selection just consumed clear
// immediately rather than waiting for the next conversation-dirtying event.
func selectionNotify() irc.ViewNotify {
	return irc.ViewNotify{
		Conversations: true,
		Messages:      true,
		Members:       irc.MemberSurfaceReset,
		Selection:     true,
	}
}

// reloadModels republishes everything, keeping a syncing channel's member panel
// suppressed. It mirrors the full-surface republish after a selection or world
// change.
func (c *Controller) reloadModels() {
	if irc.ChannelNamesSyncing(c.reducer, c.selected) {
		c.Publish(irc.ViewNotify{Conversations: true})
		return
	}
	c.Publish(irc.ViewNotifyResetAll())
}

// SelectedNetworkID returns the selected conversation's network, or "".
func (c *Controller) SelectedNetworkID() string {
	if c.selected == nil {
		return ""
	}
	return c.selected.NetworkID
}

// SelectedTarget returns the selected conversation's display target, falling
// back to the last requested target while the conversation is unknown.
func (c *Controller) SelectedTarget() string {
	if c.selected != nil {
		if conversation := c.reducer.Find(*c.selected); conversation != nil {
			return conversation.Target
		}
	}
	return c.selectedTarget
}

// SelectedConversationID returns the stable id of the selected conversation
// or "".
func (c *Controller) SelectedConversationID() string {
	if c.selected == nil {
		return ""
	}
	return irc.ConversationID(*c.selected)
}

// FocusedNetworkID returns the network the identity footer and connection
// status follow: the Status console when its model is open, else the selected
// conversation's network, else the last Status network. It reads the raw console
// flag, mirroring IrcController::focusedNetworkId's console-open read
// (`client/src/controller/reads.rs`).
func (c *Controller) FocusedNetworkID() string {
	if c.StatusConsoleOpen() {
		return c.consoleNetworkID
	}
	if c.selected != nil {
		return c.selected.NetworkID
	}
	return c.consoleNetworkID
}

// SelectConversation selects one network and target, opening no transcript for
// a conversation that does not exist yet. It mirrors
// IrcController::selectConversation (`client/src/controller/selection.rs`).
func (c *Controller) SelectConversation(networkID, target string) {
	if networkID == "" || target == "" {
		return
	}
	c.consoleNetworkID = networkID
	c.consoleOpen = false

	key := c.reducer.ConversationKey(networkID, target)
	// Moving to a different conversation withdraws a hint the previous target
	// was still publishing. It mirrors IrcController::selectConversation
	// (`client/src/controller/selection.rs`).
	changed := c.selected == nil ||
		c.selected.NetworkID != key.NetworkID ||
		c.selected.NormalizedTarget != key.NormalizedTarget
	if changed && c.typingTarget != "" {
		if previous := c.selectedSession(); previous != nil {
			previous.SendTyping(c.typingTarget, irc.TypingDone)
		}
		c.typingTarget = ""
	}
	c.selected = &key
	c.selectedTarget = target
	features := c.reducer.ServerFeatures(networkID)
	c.inbox.ConsumeConversation(networkID, target, features.CaseMapping())
	if !features.IsChannel(key.NormalizedTarget) {
		c.inbox.ConsumeMonitor(networkID, target, features.CaseMapping())
	}
	c.notifyInboxChanged()
	c.reducer.MarkSelected(key)
	c.Publish(selectionNotify())
	c.refreshConnectionStatus()
	c.notifyCapabilitiesChanged()
	if conversation := c.reducer.Find(key); conversation != nil && !features.IsChannel(key.NormalizedTarget) {
		getTarget := conversation.Target
		if getTarget == "" {
			getTarget = target
		}
		c.requestReadMarkerGetWithKey(key, getTarget)
	}
}

// SelectConversationByID resolves a irc.ConversationID and selects it. It
// reports false when the id is malformed.
func (c *Controller) SelectConversationByID(conversationID string) bool {
	key, ok := irc.ParseConversationID(conversationID)
	if !ok {
		return false
	}
	target := key.NormalizedTarget
	if conversation := c.reducer.Find(key); conversation != nil {
		target = conversation.Target
	}
	c.SelectConversation(key.NetworkID, target)
	return true
}

// OpenStatus opens the Status surface for a network. It mirrors
// IrcController::openStatus (`client/src/controller/selection.rs`).
func (c *Controller) OpenStatus(networkID string) {
	if networkID == "" {
		return
	}
	c.consoleNetworkID = networkID
	c.consoleOpen = true
	c.refreshConnectionStatus()
	c.notifySelectionChanged()
}

// ConsoleOpen reports whether the Status surface is on screen. It mirrors
// `client/src/ui/shell`'s consoleVisible:
// networkConsole ? (networkConsole.open || irc.selectedTarget.length === 0): false
// The raw console flag alone is not enough. A cleared selection leaves nothing
// else to show, so Status is the surface again; and selecting a conversation
// closes the console (see SelectConversation and the first-conversation fallback
// in Apply), so the transcript follows the conversation. Every view predicate
// reads this derived value; only the callers that mirror Qt's m_console.isOpen
// reads want the raw flag, via StatusConsoleOpen.
func (c *Controller) ConsoleOpen() bool {
	return c.consoleOpen || c.SelectedTarget() == ""
}

// outboundFrameBytes is the focused network's LINELEN, or 512 when no
// network is focused. It mirrors IrcController::focusedFrameBytes.
func (c *Controller) outboundFrameBytes() int {
	if c == nil {
		return irc.MaxClassicFrameBytes
	}
	id := c.FocusedNetworkID()
	if id == "" {
		return irc.MaxClassicFrameBytes
	}
	return c.reducer.ServerFeatures(id).LineLength()
}

// ComposerByteBudget is the UTF-8 byte cap for the composer on the current
// surface. Status is a raw line. A conversation is the PRIVMSG body that fits
// in one frame of the focused network's LINELEN. It mirrors
// IrcController::composerByteBudget.
func (c *Controller) ComposerByteBudget() int {
	if c == nil {
		return irc.ComposerByteBudget("")
	}
	return c.ComposerByteBudgetFor("")
}

// ComposerByteBudgetFor is ComposerByteBudget, tightened when draft is a
// `/me` action. It mirrors IrcController::composerByteBudgetFor.
func (c *Controller) ComposerByteBudgetFor(draft string) int {
	frame := c.outboundFrameBytes()
	if c == nil || c.ConsoleOpen() {
		return irc.ComposerByteBudget("", frame)
	}
	return irc.ComposerByteBudgetForDraft(c.SelectedTarget(), draft, frame)
}

// ClampUtf8Prefix keeps a UTF-8 prefix inside maxBytes. It mirrors
// IrcController::clampUtf8Prefix.
func (c *Controller) ClampUtf8Prefix(text string, maxBytes int) string {
	return irc.ClampUtf8Prefix(text, maxBytes)
}

// StatusConsoleOpen reports the raw Status-console model flag, mirroring
// IrcStatusConsole::isOpen. It stays true after a cleared selection, exactly as
// in the Qt client, so the focused network still follows the console and a
// command typed on the console surface is still dispatched as a Status command.
func (c *Controller) StatusConsoleOpen() bool { return c.consoleOpen }

// ClearConversationSelection forgets the selection, leaving the Status surface
// as the focused network. It mirrors IrcController::clearConversationSelection
// (`client/src/controller/selection.rs`).
func (c *Controller) ClearConversationSelection() {
	// Clearing the selection withdraws a hint the previous target was still
	// publishing. It mirrors IrcController::clearConversationSelection
	// (`client/src/controller/selection.rs`).
	if c.typingTarget != "" {
		if previous := c.selectedSession(); previous != nil {
			previous.SendTyping(c.typingTarget, irc.TypingDone)
		}
		c.typingTarget = ""
	}
	c.selected = nil
	c.selectedTarget = ""
	c.reducer.ClearSelection()
	c.Publish(selectionNotify())
	c.notifyCapabilitiesChanged()
	c.refreshConnectionStatus()
}

// OpenDirectMessage opens or creates a direct message with nick on the selected
// network. It returns false when nothing is selected, nick is empty, or the
// cause may not invent the conversation.
func (c *Controller) OpenDirectMessage(nick string) bool {
	if c.selected == nil || nick == "" {
		return false
	}
	networkID := c.selected.NetworkID
	key := c.reducer.ConversationKey(networkID, nick)
	if c.reducer.EnsureConversation(key, nick, irc.CauseUserOpen) == nil {
		return false
	}
	c.rememberOpenDirect(networkID, nick)
	c.Publish(irc.ViewNotify{Conversations: true})
	c.SelectConversation(networkID, nick)
	return true
}

// CloseDirectMessage drops the selected direct message, or a channel you have
// left, and selects its neighbor. A channel you are in stays. It returns
// false when nothing closeable is selected.
func (c *Controller) CloseDirectMessage() bool {
	networkID := c.FocusedNetworkID()
	if !c.closeSelectedConversation() {
		return false
	}
	if c.LastErrorFor(networkID) == "" {
		return true
	}
	c.setLastError(networkID, "")
	c.notifyStatusChanged()
	return true
}

// ChannelJoined reports whether the selected conversation is a channel the
// user is currently in.
func (c *Controller) ChannelJoined() bool {
	if c.selected == nil {
		return false
	}
	conversation := c.reducer.Find(*c.selected)
	if conversation == nil {
		return false
	}
	channel := conversation.Channel()
	return channel != nil && channel.Joined
}

// CanCloseSelection reports whether Close applies: a direct message, or a
// channel the user has left.
func (c *Controller) CanCloseSelection() bool {
	if c.selected == nil {
		return false
	}
	conversation := c.reducer.Find(*c.selected)
	if conversation == nil || !conversation.IsChannel() {
		return conversation != nil
	}
	channel := conversation.Channel()
	return channel != nil && !channel.Joined
}

// DropConversationAndReselect removes one conversation and, when it was the
// selected one, selects its sidebar neighbor or clears the selection. It
// mirrors IrcController::dropConversationAndReselect
// (`client/src/controller/selection.rs`).
func (c *Controller) DropConversationAndReselect(key irc.ConversationKey, forgetDirect bool) {
	conversation := c.reducer.Find(key)
	channel := conversation != nil && conversation.IsChannel()
	wasSelected := c.selected != nil && *c.selected == key
	displayTarget := key.NormalizedTarget
	if conversation != nil && conversation.Target != "" {
		displayTarget = conversation.Target
	} else if wasSelected {
		displayTarget = c.selectedTarget
	}

	var nextKey irc.ConversationKey
	hasNext := false
	if wasSelected {
		ordered := irc.SidebarOrderWithNetworks(c.reducer, c.NetworkOrder())
		if next, ok := irc.NeighborAfterDrop(ordered, key); ok {
			nextKey = next
			hasNext = true
		}
	}

	c.reducer.SetMuted(key, false)
	if forgetDirect {
		c.forgetOpenDirect(key.NetworkID, displayTarget)
	}
	if channel {
		c.reducer.DropChannel(key)
	} else {
		c.readMarkers.forgetConversation(key)
		c.reducer.DropDirectMessage(key)
	}
	c.reloadModels()
	if !wasSelected {
		return
	}
	if hasNext {
		target := nextKey.NormalizedTarget
		if neighbor := c.reducer.Find(nextKey); neighbor != nil {
			target = neighbor.Target
		}
		c.SelectConversation(nextKey.NetworkID, target)
		return
	}
	c.ClearConversationSelection()
}

func (c *Controller) dropSelectedDirectAndReselect() {
	if c.selected == nil {
		return
	}
	c.DropConversationAndReselect(*c.selected, true)
}

// SendToTarget sends a plain PRIVMSG to an arbitrary network and target. It
// uses the QuietSend cause, so it never invents a conversation. It mirrors
// IrcController::sendToTarget (`client/src/controller/send.rs`).
func (c *Controller) SendToTarget(networkID, target, text string) bool {
	if networkID == "" || target == "" || text == "" {
		c.setLastError(networkID, "Missing network, target, or text")
		c.notifyStatusChanged()
		return false
	}
	s := c.manager.Find(networkID)
	if s == nil {
		c.setLastError(networkID, "That network is not configured")
		c.notifyStatusChanged()
		return false
	}
	if s.State() != session.StateRegistered {
		c.setLastError(networkID, "Not connected")
		c.notifyStatusChanged()
		return false
	}
	if !s.SendPrivmsg(target, text) {
		c.setLastError(networkID, "Failed to send message")
		c.notifyStatusChanged()
		return false
	}
	c.rememberOpenDirect(networkID, target)
	c.reducer.EnsureConversation(c.reducer.ConversationKey(networkID, target), target, irc.CauseQuietSend)
	c.echoIfPresent(s, target, text)
	c.setLastError(networkID, "")
	c.notifyStatusChanged()
	return true
}

// echoLocal folds the user's own line into the selected transcript, unless the
// server already echoes it. It mirrors IrcController::echoLocal
// (`client/src/controller/send.rs`).
func (c *Controller) echoLocal(kind irc.MessageKind, body string) {
	if c.selected == nil || body == "" {
		return
	}
	if c.capabilities[c.selected.NetworkID].Contains(irc.CapabilityEchoMessage) {
		return
	}
	target := c.SelectedTarget()
	now := c.now()
	nick := c.CurrentNick()
	if kind == irc.KindAction {
		c.Apply(irc.ActionEvent{Conversation: *c.selected, Author: nick, Body: body, Timestamp: now, Target: target})
		return
	}
	c.Apply(irc.MessageEvent{Conversation: *c.selected, Author: nick, Body: body, Timestamp: now, Target: target})
}

// echoIfPresent echoes an existing conversation's own line. It mirrors
// IrcController::echoIfPresent (`client/src/controller/send.rs`): a
// `notice` wire echoes as NOTICE, and an echo-message network gets no local
// copy at all.
func (c *Controller) echoIfPresent(s *session.Session, target, body string) {
	if c.capabilities[s.NetworkID()].Contains(irc.CapabilityEchoMessage) {
		return
	}
	key := c.reducer.ConversationKey(s.NetworkID(), target)
	if c.reducer.Find(key) == nil {
		return
	}
	c.Apply(irc.MessageEvent{Conversation: key, Author: s.Nick(), Body: body, Timestamp: c.now(), Target: target})
}

// ConnectionStatus returns the focused network's connection status.
func (c *Controller) ConnectionStatus() string {
	return c.ConnectionStatusFor(c.FocusedNetworkID())
}

// ConnectionStatusFor returns one network's connection status. A network with
// no session is "Offline"; an empty id returns the last focused status.
func (c *Controller) ConnectionStatusFor(networkID string) string {
	if s := c.manager.Find(networkID); s != nil {
		return stateText(s.State())
	}
	if networkID == "" {
		return c.connectionStatus
	}
	return "Offline"
}

// LastError returns the focused network's last error, or "".
func (c *Controller) LastError() string {
	return c.LastErrorFor(c.FocusedNetworkID())
}

// LastErrorFor returns one network's last error, or "".
func (c *Controller) LastErrorFor(networkID string) string {
	return c.lastErrors[networkID]
}

// CurrentNick returns the focused network's current nick, or "".
func (c *Controller) CurrentNick() string {
	return c.currentNicks[c.FocusedNetworkID()]
}

// SelfAway reports whether the focused network has us marked away.
func (c *Controller) SelfAway() bool {
	networkID := c.FocusedNetworkID()
	return networkID != "" && c.reducer.SelfAway(networkID)
}

// Topic returns the selected conversation's topic, or a direct-message caption.
func (c *Controller) Topic() string {
	if c.selected == nil {
		return ""
	}
	conversation := c.reducer.Find(*c.selected)
	if conversation == nil {
		if c.IsChannel() {
			return ""
		}
		return "Direct message"
	}
	if channel := conversation.Channel(); channel != nil {
		return channel.Topic
	}
	return "Direct message with " + conversation.Target
}

// ConversationTopic returns the plain channel topic for one conversation. A
// direct message has none; the "Direct message with" caption is not a topic.
// It mirrors IrcController::conversationTopic.
func (c *Controller) ConversationTopic(networkID, target string) string {
	if c == nil || networkID == "" || target == "" {
		return ""
	}
	conversation := c.reducer.Find(c.reducer.ConversationKey(networkID, target))
	if conversation == nil {
		return ""
	}
	channel := conversation.Channel()
	if channel == nil {
		return ""
	}
	return irc.PlainIrcText(channel.Topic)
}

// PeerRealname returns a nick's meaningful GECOS, or "" when it is unknown
// or a placeholder. It mirrors IrcController::peerRealname.
func (c *Controller) PeerRealname(networkID, nick string) string {
	if c == nil || networkID == "" || nick == "" {
		return ""
	}
	stored := c.reducer.NickPresence(networkID, nick).Realname
	if !irc.MeaningfulRealname(stored, nick) {
		return ""
	}
	return stored
}

// JumpScore ranks one jump row. It mirrors IrcController::jumpScore.
func JumpScore(query, name, detail string) int {
	return irc.JumpScore(query, name, detail)
}

// JumpResultLimit is how many Ctrl+K rows the overlay keeps.
func JumpResultLimit() int { return irc.JumpResultLimit }

// SelectedPeerHeader returns the query header for the selected direct message.
// A channel, the console, and an empty selection report false. Presence is
// "online", "away", or "offline". Realname is the meaningful gecos. Labels
// are the short account, operator, and bot list.
func (c *Controller) SelectedPeerHeader() (PeerHeader, bool) {
	if c.consoleOpen || c.selected == nil || c.IsChannel() {
		return PeerHeader{}, false
	}
	nick := c.SelectedTarget()
	if conversation := c.reducer.Find(*c.selected); conversation != nil && conversation.Target != "" {
		nick = conversation.Target
	}
	if nick == "" {
		return PeerHeader{}, false
	}
	normalized := c.reducer.ConversationKey(c.selected.NetworkID, nick).NormalizedTarget
	presence := "offline"
	switch c.reducer.PeerPresence(c.selected.NetworkID, normalized) {
	case irc.PeerOnline:
		presence = "online"
	case irc.PeerAway:
		presence = "away"
	}
	return PeerHeader{
		Nick:     nick,
		Presence: presence,
		Realname: c.reducer.MeaningfulRealname(c.selected.NetworkID, nick),
		Labels:   c.reducer.PeerFactLabels(c.selected.NetworkID, nick),
	}, true
}

// IsChannel reports whether the selected target is a channel under the
// network's advertised CHANTYPES.
func (c *Controller) IsChannel() bool {
	if c.selected == nil {
		return false
	}
	features := c.reducer.ServerFeatures(c.selected.NetworkID)
	return features.IsChannel(c.SelectedTarget())
}

// PeopleCount returns the selected channel's member count, or 0.
func (c *Controller) PeopleCount() int {
	if c.selected == nil {
		return 0
	}
	return len(c.reducer.OrderedMembers(*c.selected))
}

// TypingNicks returns the display nicks currently typing in the selected
// conversation.
func (c *Controller) TypingNicks() []string {
	if c.selected == nil {
		return nil
	}
	return c.reducer.TypingNicks(*c.selected, c.now())
}

// HasAwayPresence reports whether the selected network negotiated
// away-notify.
func (c *Controller) HasAwayPresence() bool {
	return c.selected != nil &&
		c.capabilities[c.selected.NetworkID].Contains(irc.CapabilityAwayNotify)
}

// HasMemberStatus reports whether the selected network negotiated both
// draft/metadata-2 and batch.
func (c *Controller) HasMemberStatus() bool {
	if c.selected == nil {
		return false
	}
	caps := c.capabilities[c.selected.NetworkID]
	return caps.Contains(irc.CapabilityMemberMetadata) && caps.Contains(irc.CapabilityBatch)
}

// HasTyping reports whether the selected network negotiated message-tags.
func (c *Controller) HasTyping() bool {
	return c.selected != nil &&
		c.capabilities[c.selected.NetworkID].Contains(irc.CapabilityMessageTags)
}

// UnreadCountFor returns the summed unread count across one network's
// conversations.
func (c *Controller) UnreadCountFor(networkID string) int {
	if networkID == "" {
		return 0
	}
	total := 0
	for key, conversation := range c.reducer.Conversations() {
		if key.NetworkID == networkID {
			total += conversation.Unread
		}
	}
	return total
}

// MentionFor reports whether any conversation on one network has an unread
// mention.
func (c *Controller) MentionFor(networkID string) bool {
	if networkID == "" {
		return false
	}
	for key, conversation := range c.reducer.Conversations() {
		if key.NetworkID == networkID && conversation.Mentions > 0 {
			return true
		}
	}
	return false
}

// MarkAllRead marks every conversation read. Sidebar badges follow the cleared
// unread and mention counts. It mirrors IrcController::markAllRead.
func (c *Controller) MarkAllRead() {
	if !c.reducer.MarkAllRead() {
		return
	}
	c.Publish(irc.ViewNotify{Conversations: true})
}

// SetWindowActive records focus. Gaining focus consumes the selected
// conversation's unread; the "new messages" mark survives. It mirrors
// IrcController::setWindowActive (`client/src/controller/selection.rs`).
func (c *Controller) SetWindowActive(active bool) {
	c.reducer.SetWindowActive(active)
	c.viewport.Focused = active
	if !active || c.selected == nil {
		return
	}
	if c.reducer.MarkRead(*c.selected) {
		c.Publish(irc.ViewNotify{Conversations: true})
	}
}

// SetMuted records the muted flag for one conversation.
func (c *Controller) SetMuted(networkID, target string, muted bool) {
	if networkID == "" || target == "" {
		return
	}
	c.reducer.SetMuted(c.reducer.ConversationKey(networkID, target), muted)
	c.Publish(irc.ViewNotify{Conversations: true})
}

// Start activates one network's session and reports whether it ended up live.
// A missing network sets its last error. It mirrors IrcController::start
// (`client/src/controller/controller.rs`).
func (c *Controller) Start(networkID string) bool {
	if c.manager.Find(networkID) == nil {
		c.setLastError(networkID, "That network is not configured")
		c.notifyStatusChanged()
		return false
	}
	c.setLastError(networkID, "")
	started := c.manager.Activate(networkID)
	c.refreshConnectionStatus()
	return started
}

// Disconnect stops the live session for networkID while keeping it registered
// so the model can start it again with Apply. It mirrors
// IrcConnection::disconnectSelected -> IrcSession::quit: a missing session or an
// already-idle one reports false. Returns true when a session was stopped.
// A bouncer takes the networks behind it down too.
func (c *Controller) Disconnect(networkID string) bool {
	return c.disconnectWithReason(networkID, "")
}

func (c *Controller) disconnectWithReason(networkID, reason string) bool {
	s := c.manager.Find(networkID)
	stopped := s != nil && s.Quit(reason)
	for _, id := range c.BouncerNetworkIDs(networkID) {
		if c.disconnectWithReason(id, reason) {
			stopped = true
		}
	}
	if stopped {
		c.refreshConnectionStatus()
	}
	return stopped
}

// CanDisconnect reports whether there is anything to stop: the session is live
// or, for a bouncer, any network behind it is.
func (c *Controller) CanDisconnect(networkID string) bool {
	return c.SessionIsLive(networkID) ||
		slices.ContainsFunc(c.BouncerNetworkIDs(networkID), c.SessionIsLive)
}

// SessionIsLive reports whether networkID is registered and its session is not
// Idle or Failed.
func (c *Controller) SessionIsLive(networkID string) bool {
	return c.manager.IsLive(networkID)
}

// AddSession creates and registers a session for config, wires this controller
// as its handler, and records the configured nick. A nil clock falls back to
// the controller's clock.
func (c *Controller) AddSession(config session.SessionConfig, transport session.Transport, clock session.Clock) (*session.Session, error) {
	if clock == nil {
		clock = c.clock
	}
	s, err := c.manager.Create(config, transport, clock)
	if err != nil {
		return nil, err
	}
	c.currentNicks[config.NetworkID] = config.Nick
	networkID := config.NetworkID
	s.SetChatHistoryResume(func(target string) (time.Time, bool) {
		// The session invokes this after releasing its own mutex. Take the
		// controller lock so the lookup does not race a shell turn.
		c.Lock()
		defer c.Unlock()
		if when, ok := c.playback.ResumeTime(networkID, target); ok {
			return when, true
		}
		// Registered is delivered after the read that carried 001 is released.
		// A self-JOIN in that same read runs first. The store still holds the
		// previous connection's stamps, which is the snapshot that delivery
		// is about to take. Once the snapshot exists, a missing target stays
		// missing so a live line cannot move this connection's AFTER bound.
		if c.playback.snapshotTaken(networkID) {
			return time.Time{}, false
		}
		features := c.reducer.ServerFeatures(networkID)
		return c.playbackTimes.Noted(networkID, target, features.CaseMapping())
	})
	s.SetHandler(c)
	c.hydrateMutes(config.NetworkID)
	c.syncHighlightWords(config.NetworkID)
	return s, nil
}

// DiscardSession stops and unregisters one network's session. It reports false
// when there is no such session.
func (c *Controller) DiscardSession(networkID string) bool {
	if c.manager.Find(networkID) == nil {
		return false
	}
	c.reducer.Apply(irc.SelfAwayEvent{NetworkID: networkID, Away: false}, c.now())
	delete(c.currentNicks, networkID)
	delete(c.capabilities, networkID)
	c.statusConsole.Clear(networkID)
	c.autoaway.ForgetNetwork(networkID)
	delete(c.openDirectsMotdSeen, networkID)
	c.monitor.ForgetPresence(networkID)
	c.channelLists.Forget(networkID)
	if current := c.ChannelListSnapshot(); current.NetworkID == networkID {
		c.channelList.Clear()
		c.channelListOpen = false
	}
	c.manager.Discard(networkID)
	c.notifyCapabilitiesChanged()
	c.notifyStatusChanged()
	return true
}

// ForgetNetworkState drops every controller and reducer fact about a network
// while keeping its session. It mirrors forget_network
// (`client/src/controller/networks.rs`). Sidebar order and collapse are cleared
// in memory here; the Connect sheet's RemoveSelected persists them together
// with the profile remove in one Sync via PersistForgetNetwork.
func (c *Controller) ForgetNetworkState(networkID string) {
	if networkID == "" {
		return
	}
	c.reducer.ForgetNetwork(networkID)
	delete(c.currentNicks, networkID)
	delete(c.capabilities, networkID)
	delete(c.lastErrors, networkID)
	delete(c.unawaySent, networkID)
	c.commands.ForgetNetwork(networkID)
	c.replies.Forget(networkID)
	c.monitor.ForgetPresence(networkID)
	c.autoaway.ForgetNetwork(networkID)
	c.readMarkerForgetNetwork(networkID)
	delete(c.openDirectsMotdSeen, networkID)
	c.openDirects.Forget(networkID)
	c.closed.Forget(networkID)
	c.playbackTimes.Forget(networkID)
	c.scrollPlaces.Forget(networkID)
	c.playback.DropSnapshot(networkID)
	c.channelLists.Forget(networkID)
	c.inbox.PurgeNetwork(networkID)
	c.notifyInboxChanged()
	c.networkOrder = slices.DeleteFunc(c.networkOrder, func(id string) bool {
		return id == networkID
	})
	delete(c.networkCollapsed, networkID)
	if current := c.ChannelListSnapshot(); current.NetworkID == networkID {
		c.channelList.Clear()
		c.channelListOpen = false
	}
	if c.selected != nil && c.selected.NetworkID == networkID {
		c.ClearConversationSelection()
	}
	c.reloadModels()
	c.notifyCapabilitiesChanged()
	c.notifyStatusChanged()
}

// PersistForgetNetwork writes one settings Sync that removes networks/<id>
// when removeProfile is set and stores networkOrder / collapsedNetworks with
// that id omitted. Call before ForgetNetworkState so a blocked Sync leaves
// controller memory and Connect-sheet secrets untouched.
func (c *Controller) PersistForgetNetwork(networkID string, removeProfile bool) storage.Status {
	if c.ephemeral {
		return storage.StatusWritten
	}
	settings := storage.OpenSettings("")
	if blocked := settings.WriteBlocked(); blocked != storage.StatusWritten {
		return blocked
	}
	if removeProfile && networkID != "" {
		settings.RemoveGroup(storedNetworksGroup + "/" + networkID)
	}
	// Lists as they will look after the forget; skip networkID even though it
	// is still in memory and still in the stored-profile cache.
	storedOnly := make([]string, 0, len(c.networkOrder))
	for _, id := range c.networkOrder {
		if id == networkID {
			continue
		}
		if c.isStoredNetwork(id) {
			storedOnly = append(storedOnly, id)
		}
	}
	collapsed := make([]string, 0, len(c.networkCollapsed))
	for _, id := range c.collapsedNetworkIDs() {
		if id == networkID || isChildIDOf(id, networkID) {
			continue
		}
		collapsed = append(collapsed, id)
	}
	writePreferenceList(settings, networkOrderKey, storedOnly)
	writePreferenceList(settings, collapsedNetworksKey, collapsed)
	status := settings.Sync()
	if status == storage.StatusWritten {
		c.RefreshStoredProfileIDs()
	}
	return status
}

// SetNetworkOrder records the network display order, republishes the sidebar
// and persists the order unless ephemeral. An unchanged order is a no-op. It
// mirrors IrcController::setNetworkOrder (`client/src/controller/networks.rs`)
// plus IrcConnection::persistNetworkOrder.
func (c *Controller) SetNetworkOrder(order []string) {
	// A network behind a bouncer has no place of its own to record.
	order = slices.DeleteFunc(slices.Clone(order), c.isBouncerChild)
	if stringSlicesEqual(c.networkOrder, order) {
		return
	}
	c.networkOrder = append([]string(nil), order...)
	c.persistNetworkOrder()
	c.Publish(irc.ViewNotify{Conversations: true})
}

// persistNetworkOrder saves the recorded sidebar order. An ephemeral
// controller never touches disk.
func (c *Controller) persistNetworkOrder() {
	if c.ephemeral {
		return
	}
	storedOnly := make([]string, 0, len(c.networkOrder))
	for _, id := range c.networkOrder {
		if c.isStoredNetwork(id) {
			storedOnly = append(storedOnly, id)
		}
	}
	savePreferenceList(networkOrderKey, storedOnly)
}

// persistCollapsedNetworks saves the collapsed ids in display order.
func (c *Controller) persistCollapsedNetworks() {
	if c.ephemeral {
		return
	}
	savePreferenceList(collapsedNetworksKey, c.collapsedNetworkIDs())
}

// collapsedNetworkIDs returns the ids currently collapsed, in display order,
// then the ones behind a saved bouncer that has not listed its networks yet, so
// a save before that keeps them folded.
func (c *Controller) collapsedNetworkIDs() []string {
	order := c.NetworkOrder()
	ids := make([]string, 0, len(order))
	for _, id := range order {
		if c.networkCollapsed[id] {
			ids = append(ids, id)
		}
	}
	unlisted := len(ids)
	for id := range c.networkCollapsed {
		if !slices.Contains(order, id) && slices.ContainsFunc(c.storedProfileIDs,
			func(parent string) bool { return isChildIDOf(id, parent) }) {
			ids = append(ids, id)
		}
	}
	sort.Strings(ids[unlisted:])
	return ids
}

// IsNetworkCollapsed reports whether the sidebar collapses one network. An
// empty id is never collapsed.
func (c *Controller) IsNetworkCollapsed(networkID string) bool {
	return networkID != "" && c.isKnownNetwork(networkID) && c.networkCollapsed[networkID]
}

// SetNetworkCollapsed records whether the sidebar collapses one network and
// republishes the sidebar when the flag moved. An empty id is a no-op.
func (c *Controller) SetNetworkCollapsed(networkID string, collapsed bool) {
	if networkID == "" {
		return
	}
	if c.networkCollapsed[networkID] == collapsed {
		return
	}
	if collapsed {
		c.networkCollapsed[networkID] = true
	} else {
		delete(c.networkCollapsed, networkID)
	}
	c.persistCollapsedNetworks()
	c.Publish(irc.ViewNotify{Conversations: true})
}

// SetAllNetworksCollapsed collapses or expands every network in the current
// display order, publishing the sidebar once. It is a no-op when every network
// already has the requested value.
func (c *Controller) SetAllNetworksCollapsed(collapsed bool) {
	order := c.NetworkOrder()
	changed := false
	for _, id := range order {
		if c.networkCollapsed[id] != collapsed {
			changed = true
			break
		}
	}
	if !changed {
		return
	}
	for _, id := range order {
		if collapsed {
			c.networkCollapsed[id] = true
		} else {
			delete(c.networkCollapsed, id)
		}
	}
	c.persistCollapsedNetworks()
	c.Publish(irc.ViewNotify{Conversations: true})
}

// MoveNetwork moves one network by delta places in the effective display order
// and reports whether the order changed. It returns false for a zero delta, an
// unknown network, or a move past either end of the list. Focus stays with the
// network id; the controller keeps no focus.
func (c *Controller) MoveNetwork(networkID string, delta int) bool {
	if !c.isMovableNetwork(networkID) {
		return false
	}
	order := c.NetworkOrder()
	movablePos := make([]int, 0, len(order))
	movable := make([]string, 0, len(order))
	for index, id := range order {
		if !c.isMovableNetwork(id) {
			continue
		}
		movablePos = append(movablePos, index)
		movable = append(movable, id)
	}
	idx := -1
	for index, id := range movable {
		if id == networkID {
			idx = index
			break
		}
	}
	if idx < 0 || delta == 0 {
		return false
	}
	target := idx + delta
	if target < 0 || target >= len(movable) {
		return false
	}
	moved := make([]string, 0, len(movable)-1)
	moved = append(moved, movable[:idx]...)
	moved = append(moved, movable[idx+1:]...)
	reordered := make([]string, 0, len(movable))
	reordered = append(reordered, moved[:target]...)
	reordered = append(reordered, networkID)
	reordered = append(reordered, moved[target:]...)
	newOrder := append([]string(nil), order...)
	for index, id := range reordered {
		newOrder[movablePos[index]] = id
	}
	c.SetNetworkOrder(newOrder)
	return true
}

func (c *Controller) handleMessage(networkID string, message irc.Message) {
	// The playback clock reads every inbound PRIVMSG before routing, so a line
	// that only lands on another client's transcript still resumes there.
	c.notePlaybackClock(networkID, message)
	if message.Command == "FAIL" {
		c.replies.RouteOwnMetadataFail(networkID, message)
	}
	switch message.Command {
	case "005":
		if len(message.Params) > 2 {
			features := c.reducer.ServerFeatures(networkID)
			last := len(message.Params) - 1
			for index := 1; index < last; index++ {
				features.ApplyToken(irc.WireText([]byte(message.Params[index])))
			}
			c.reducer.SetServerFeatures(networkID, features)
			c.monitor.SubscribeMonitors(networkID)
			c.notifyViewChanged()
		}
		return
	case "730":
		c.monitor.HandleMonitorPresence(networkID, message, true)
		return
	case "731":
		c.monitor.HandleMonitorPresence(networkID, message, false)
		return
	case "734":
		c.monitor.HandleMonitorListFull(networkID, message)
		return
	}
	if c.handleChannelListMessage(networkID, message) {
		return
	}
	if message.Command == "376" || message.Command == "422" {
		// A burst of 005 tokens is applied above without touching the models
		// MOTD end latches the case mapping and restores open directs.
		features := c.reducer.ServerFeatures(networkID)
		if !features.CaseMappingKnown() {
			features.MarkCaseMappingKnown()
			c.reducer.SetServerFeatures(networkID, features)
		}
		c.noteOpenDirectsMotd(networkID)
	}

	features := c.reducer.ServerFeatures(networkID)
	currentNick := c.currentNicks[networkID]
	events := irc.Translate(networkID, currentNick, features, message, c.now(),
		func(channel, sender string) (string, bool) {
			return c.reducer.JoinedMemberChannel(networkID, channel, sender)
		})
	for index, event := range events {
		if nick, ok := event.(irc.NickEvent); ok {
			if features.CaseMapping().Equals(nick.OldNick, currentNick) {
				c.currentNicks[networkID] = nick.NewNick
			}
		}
		// A WHO line is away, then nick facts, for one person. The member
		// snapshot reads both from the reducer, so it rebuilds once.
		// Other pairs stay separate: a repeated account event can return
		// before it publishes, and skipping the first row would drop it.
		c.coalesceMemberRow = false
		if index+1 < len(events) {
			_, away := event.(irc.AwayEvent)
			_, facts := events[index+1].(irc.NickFactsEvent)
			if away && facts {
				nick, nickOK := memberRowNick(c.reducer, event)
				next, nextOK := memberRowNick(c.reducer, events[index+1])
				c.coalesceMemberRow = nickOK && nextOK && nick == next
			}
		}
		c.Apply(event)
		c.coalesceMemberRow = false
		if join, ok := event.(irc.JoinEvent); ok {
			mapping := features.CaseMapping()
			selfJoin := mapping.Equals(join.Nick, currentNick)
			joinKey := c.reducer.ConversationKey(join.NetworkID, join.Channel)
			if selfJoin && c.commands.TakeCancelledSelfJoin(joinKey) {
				if s := c.manager.Find(join.NetworkID); s != nil {
					s.Part(join.Channel)
				}
				// Close drops the row. Leave keeps it, just not joined.
				if c.reducer.Closed(joinKey) {
					c.dismissChannel(join.NetworkID, join.Channel)
				} else {
					c.markChannelLeft(join.NetworkID, join.Channel)
				}
				continue
			}
			if selfJoin && features.IsChannel(join.Channel) {
				c.inbox.ConsumeInvite(join.NetworkID, join.Channel, mapping)
				c.notifyInboxChanged()
				if s := c.manager.Find(join.NetworkID); s != nil {
					if pending, ok := s.PendingInvite(); ok &&
						mapping.Equals(join.Channel, pending.Channel) {
						c.SelectConversation(join.NetworkID, join.Channel)
					}
					// A channel joined before the playback request still
					// needs its own PLAY; a batch already kept ends the retry.
					c.playback.NoteJoinedChannel(join.NetworkID, join.Channel)
					c.requestChannelPlayback(s, join.Channel)
				}
			}
		}
	}
}

func (c *Controller) handleCapabilities(networkID string, capabilities irc.CapabilitySet) {
	previous := c.capabilities[networkID]
	c.capabilities[networkID] = capabilities
	dropped := func(capability irc.Capability) bool {
		return previous.Contains(capability) && !capabilities.Contains(capability)
	}
	awayDropped := dropped(irc.CapabilityAwayNotify)
	metadataDropped := dropped(irc.CapabilityMemberMetadata) || dropped(irc.CapabilityBatch)
	if awayDropped || metadataDropped {
		c.reducer.ClearPresenceFacts(networkID, awayDropped, metadataDropped)
		if metadataDropped {
			c.peerMetadataEpoch++
		}
		c.reloadModels()
	}
	if dropped(irc.CapabilityMessageTags) {
		c.reducer.ClearTypingFacts(networkID)
	}
	if dropped(irc.CapabilityReadMarker) {
		c.readMarkerClearAwaitingNetwork(networkID)
	}
	c.notifyCapabilitiesChanged()
	// A CAP DEL chathistory can hand history to ZNC playback mid-session.
	if s := c.manager.Find(networkID); s != nil && s.State() == session.StateRegistered {
		c.requestZncPlayback(s)
	}
}

// noteKeptReplay drains the replay/remembered-query hand-offs the reducer
// produces: keeping playback clocks for landed replay lines, and remembering
// queries the user replied to. It mirrors noteKeptReplay
// (`client/src/controller/playback.rs`).
func (c *Controller) noteKeptReplay() {
	c.playback.NoteKeptReplay(c.zncPlaybackOwnsHistory)
	// A kept self line means the user replied in that query. Remember it only
	// when the direct exists; a dropped self-only batch must not.
	for _, query := range c.reducer.TakeRememberedQueries() {
		if c.reducer.Find(c.reducer.ConversationKey(query.NetworkID, query.Target)) == nil {
			continue
		}
		c.rememberOpenDirect(query.NetworkID, query.Target)
	}
}

// notePlaybackClock forwards one inbound line to the playback coordinator. It
// mirrors IrcController::notePlaybackClock.
func (c *Controller) notePlaybackClock(networkID string, message irc.Message) {
	c.playback.NotePlaybackClock(networkID, message,
		c.currentNicks[networkID],
		c.zncPlaybackOwnsHistory(networkID))
}

// chatHistoryCap reports whether the network negotiated chathistory and batch.
// It mirrors IrcController::chatHistoryCap (`client/src/controller/playback.rs`).
func (c *Controller) chatHistoryCap(networkID string) bool {
	caps := c.capabilities[networkID]
	return caps.Contains(irc.CapabilityChatHistory) && caps.Contains(irc.CapabilityBatch)
}

// zncPlaybackOwnsHistory reports whether ZNC *playback PLAY fills this
// network's history. CHATHISTORY owns it when the server offers both: Ergo
// answers a PLAY with chathistory batches the session cannot tell from its
// CHATHISTORY answers. It mirrors IrcController::zncPlaybackOwnsHistory.
func (c *Controller) zncPlaybackOwnsHistory(networkID string) bool {
	return c.capabilities[networkID].Contains(irc.CapabilityZncPlayback) && !c.chatHistoryCap(networkID)
}

// persistableDirectTarget reports whether target is a direct message worth
// persisting: non-empty, not a channel, and not a network service. It mirrors
// IrcController::persistableDirectTarget (`client/src/controller/persistence.rs`).
func (c *Controller) persistableDirectTarget(networkID, target string) bool {
	if networkID == "" || target == "" {
		return false
	}
	features := c.reducer.ServerFeatures(networkID)
	if features.IsChannel(target) {
		return false
	}
	return !irc.TargetLooksLikeService(target, features)
}

// persistClosed writes one closed channel into the store that survives welcome.
func (c *Controller) persistClosed(key irc.ConversationKey, closed bool) {
	if c.closed == nil || key.NetworkID == "" || key.NormalizedTarget == "" {
		return
	}
	features := c.reducer.ServerFeatures(key.NetworkID)
	mapping := features.CaseMapping()
	if closed {
		c.closed.Add(key.NetworkID, key.NormalizedTarget, mapping)
		return
	}
	c.closed.Remove(key.NetworkID, key.NormalizedTarget, mapping)
}

// containsClosed reports a channel close that welcome already dropped from memory.
func (c *Controller) containsClosed(key irc.ConversationKey) bool {
	if c.closed == nil || key.NetworkID == "" || key.NormalizedTarget == "" {
		return false
	}
	features := c.reducer.ServerFeatures(key.NetworkID)
	mapping := features.CaseMapping()
	return c.closed.Contains(key.NetworkID, key.NormalizedTarget, mapping)
}

// otherReopenedDirect reports a live message, notice, or action from someone
// else that is about to recreate a query the user closed. The check runs
// before the reducer inserts the row and clears nothing on its own.
func (c *Controller) otherReopenedDirect(event irc.Event) (networkID, target string, ok bool) {
	var key irc.ConversationKey
	var author, stored string
	if message, matched := messageEventOf(event); matched {
		key, author, stored = message.Conversation, message.Author, message.Target
	} else if notice, matched := noticeEventOf(event); matched {
		key, author, stored = notice.Conversation, notice.Author, notice.Target
	} else if action, matched := actionEventOf(event); matched {
		key, author, stored = action.Conversation, action.Author, action.Target
	} else {
		return "", "", false
	}
	features := c.reducer.ServerFeatures(key.NetworkID)
	if features.IsChannel(key.NormalizedTarget) {
		return "", "", false
	}
	mapping := features.CaseMapping()
	if mapping.Equals(author, c.currentNicks[key.NetworkID]) {
		return "", "", false
	}
	if c.reducer.Find(key) != nil {
		return "", "", false
	}
	if stored == "" {
		stored = key.NormalizedTarget
	}
	if c.closed == nil {
		return "", "", false
	}
	if !c.closed.Contains(key.NetworkID, stored, mapping) &&
		!c.closed.Contains(key.NetworkID, key.NormalizedTarget, mapping) {
		return "", "", false
	}
	return key.NetworkID, stored, true
}

// rememberOpenDirect records a direct message worth restoring. It mirrors
// IrcController::rememberOpenDirect (`client/src/controller/persistence.rs`).
func (c *Controller) rememberOpenDirect(networkID, target string) {
	if !c.persistableDirectTarget(networkID, target) {
		return
	}
	conversation := c.reducer.Find(c.reducer.ConversationKey(networkID, target))
	if conversation != nil && conversation.IsChannel() {
		return
	}
	stored := target
	if conversation != nil && conversation.Target != "" {
		stored = conversation.Target
	}
	features := c.reducer.ServerFeatures(networkID)
	mapping := features.CaseMapping()
	c.openDirects.Undismiss(networkID, stored, mapping)
	c.openDirects.Add(networkID, stored, mapping)
	if c.closed != nil {
		c.closed.Remove(networkID, stored, mapping)
	}
}

// forgetOpenDirect drops a remembered direct message. It mirrors
// IrcController::forgetOpenDirect (`client/src/controller/persistence.rs`).
func (c *Controller) forgetOpenDirect(networkID, target string) {
	if networkID == "" || target == "" {
		return
	}
	features := c.reducer.ServerFeatures(networkID)
	mapping := features.CaseMapping()
	c.openDirects.Remove(networkID, target, mapping)
	c.openDirects.Dismiss(networkID, target, mapping)
	if c.closed != nil {
		c.closed.Add(networkID, target, mapping)
	}
}

// noteSelfAuthoredDirect remembers target when the event author is our own
// current nick and the conversation is an existing non-channel. It mirrors the
// message/notice/action branches that remember open directs
// (`client/src/controller/persistence.rs`).
func (c *Controller) noteSelfAuthoredDirect(networkID, author, target string) {
	features := c.reducer.ServerFeatures(networkID)
	mapping := features.CaseMapping()
	if !mapping.Equals(author, c.currentNicks[networkID]) {
		return
	}
	conversation := c.reducer.Find(c.reducer.ConversationKey(networkID, target))
	if conversation != nil && !conversation.IsChannel() {
		c.rememberOpenDirect(networkID, target)
	}
}

// noteOpenDirectsMotd restores the network's open directs once, at MOTD end
// then releases held query playback, asks the bouncer for buffers, and catches
// up with CHATHISTORY from the last place reached. It mirrors
// IrcController::noteOpenDirectsMotd (`client/src/controller/persistence.rs`).
func (c *Controller) noteOpenDirectsMotd(networkID string) {
	if networkID == "" || c.openDirectsMotdSeen[networkID] {
		return
	}
	c.openDirectsMotdSeen[networkID] = true
	c.restoreOpenDirects(networkID)
	// Held self-only query batches splice into directs this restore just
	// opened. Release after restore, and do not drop them first.
	spliced := c.reducer.ReleasePendingQueryPlayback(networkID)
	c.noteKeptReplay()
	if spliced {
		c.Publish(irc.ViewNotify{Conversations: true, Messages: true})
	}
	if s := c.manager.Find(networkID); s != nil {
		c.requestZncPlayback(s)
		c.requestChatHistoryCatchUp(s)
	}
}

// restoreOpenDirects reopens the persisted direct messages that are not already
// loaded. It mirrors IrcController::restoreOpenDirects
// (`client/src/controller/persistence.rs`).
func (c *Controller) restoreOpenDirects(networkID string) {
	if !c.ReopenDirects() || networkID == "" {
		return
	}
	prune := c.openDirectsMotdSeen[networkID]
	features := c.reducer.ServerFeatures(networkID)
	mapping := features.CaseMapping()
	created := false
	for _, target := range c.openDirects.Listed(networkID, mapping) {
		if !c.persistableDirectTarget(networkID, target) {
			if prune {
				c.openDirects.Remove(networkID, target, mapping)
			}
			continue
		}
		key := c.reducer.ConversationKey(networkID, target)
		if c.reducer.Find(key) != nil {
			continue
		}
		if c.reducer.EnsureConversation(key, target, irc.CauseRestore) != nil {
			created = true
		} else if prune {
			c.openDirects.Remove(networkID, target, mapping)
		}
	}
	if !created {
		return
	}
	c.reloadModels()
}

// requestZncPlayback asks the session's bouncer for the buffers it may hold. It
// mirrors IrcController::requestZncPlayback (`client/src/controller/playback.rs`).
func (c *Controller) requestZncPlayback(s *session.Session) {
	if s == nil {
		return
	}
	networkID := s.NetworkID()
	features := c.reducer.ServerFeatures(networkID)
	restoredDirects := c.openDirects.Listed(networkID, features.CaseMapping())
	c.playback.Request(s,
		c.zncPlaybackOwnsHistory(networkID),
		c.openDirectsMotdSeen[networkID],
		restoredDirects,
		func(target string) bool {
			return c.persistableDirectTarget(networkID, target)
		})
}

// requestChatHistoryCatchUp fills lines that arrived while away when the
// server offers chathistory. It mirrors IrcController::requestChatHistoryCatchUp.
func (c *Controller) requestChatHistoryCatchUp(s *session.Session) {
	if s == nil {
		return
	}
	networkID := s.NetworkID()
	features := c.reducer.ServerFeatures(networkID)
	c.playback.RequestCatchUp(
		s,
		c.chatHistoryCap(networkID),
		c.openDirectsMotdSeen[networkID],
		c.openDirects.Listed(networkID, features.CaseMapping()),
		func(target string) bool {
			return c.persistableDirectTarget(networkID, target)
		},
		c.now(),
	)
}

// requestChannelPlayback retries one joined channel's PLAY. It mirrors
// IrcController::requestZncChannelPlayback (`client/src/controller/playback.rs`).
func (c *Controller) requestChannelPlayback(s *session.Session, channel string) {
	if s == nil {
		return
	}
	networkID := s.NetworkID()
	c.playback.RequestChannelPlayback(s, channel,
		c.zncPlaybackOwnsHistory(networkID),
		c.openDirectsMotdSeen[networkID])
}

func (c *Controller) refreshConnectionStatus() {
	if s := c.manager.Find(c.FocusedNetworkID()); s != nil {
		c.connectionStatus = stateText(s.State())
	}
	c.notifyStatusChanged()
}

func (c *Controller) setLastError(networkID, message string) {
	if message == "" {
		delete(c.lastErrors, networkID)
		return
	}
	c.lastErrors[networkID] = message
}

func (c *Controller) notifySelectionChanged() {
	if c.OnSelectionChanged != nil {
		c.OnSelectionChanged()
	}
}

func (c *Controller) notifyStatusChanged() {
	if c.OnStatusChanged != nil {
		c.OnStatusChanged()
	}
}

func (c *Controller) notifyCapabilitiesChanged() {
	if c.OnCapabilitiesChanged != nil {
		c.OnCapabilitiesChanged()
	}
}

func (c *Controller) notifyViewChanged() {
	if c.OnViewChanged != nil {
		c.OnViewChanged()
	}
}

// stateText maps a session state to the footer text. It mirrors the anonymous
// stateText in `client/src/controller/snapshots.rs`.
func stateText(state session.SessionState) string {
	switch state {
	case session.StateIdle, session.StateFailed:
		return "Offline"
	case session.StateConnecting, session.StateStsUpgrading, session.StateCapLs,
		session.StateCapReq, session.StateSasl, session.StateRegistering:
		return "Connecting"
	case session.StateRegistered:
		return "Connected"
	case session.StateClosing:
		return "Disconnecting"
	case session.StateReconnecting:
		return "Reconnecting"
	}
	return "Offline"
}

// accountsMoved reports whether an event can move an account fact. It mirrors
// the accountsMoved ladder in IrcController::apply.
func accountsMoved(kind irc.EventKind, event irc.Event) bool {
	switch kind {
	case irc.EventAccount, irc.EventWelcome, irc.EventPart, irc.EventQuit,
		irc.EventKick, irc.EventNick:
		return true
	case irc.EventJoin:
		join, ok := event.(irc.JoinEvent)
		return ok && join.Account != nil
	}
	return false
}

// servicesAccountMatches compares two account values with empty and "*"
// treated as the same "no account". It mirrors servicesAccountMatches (account equality with empty/`*` folded).
func servicesAccountMatches(stored, incoming string) bool {
	return canonicalAccount(stored) == canonicalAccount(incoming)
}

func canonicalAccount(value string) string {
	if value == "" || value == "*" {
		return ""
	}
	return value
}

// nickEventOf unwraps a NickEvent value or pointer. It mirrors the reducer's
// dereferenceEvent so Controller.Apply handles either shape.
func nickEventOf(event irc.Event) (irc.NickEvent, bool) {
	switch value := event.(type) {
	case irc.NickEvent:
		return value, true
	case *irc.NickEvent:
		if value != nil {
			return *value, true
		}
	}
	return irc.NickEvent{}, false
}

// messageEventOf unwraps a MessageEvent value or pointer.
func messageEventOf(event irc.Event) (irc.MessageEvent, bool) {
	switch value := event.(type) {
	case irc.MessageEvent:
		return value, true
	case *irc.MessageEvent:
		if value != nil {
			return *value, true
		}
	}
	return irc.MessageEvent{}, false
}

// noticeEventOf unwraps a NoticeEvent value or pointer.
func noticeEventOf(event irc.Event) (irc.NoticeEvent, bool) {
	switch value := event.(type) {
	case irc.NoticeEvent:
		return value, true
	case *irc.NoticeEvent:
		if value != nil {
			return *value, true
		}
	}
	return irc.NoticeEvent{}, false
}

// actionEventOf unwraps an ActionEvent value or pointer.
func actionEventOf(event irc.Event) (irc.ActionEvent, bool) {
	switch value := event.(type) {
	case irc.ActionEvent:
		return value, true
	case *irc.ActionEvent:
		if value != nil {
			return *value, true
		}
	}
	return irc.ActionEvent{}, false
}

// firstConversation picks the (network, normalized target) minimum so the
// auto-selection matches the reducer's std::map begin.
func firstConversation(reducer *irc.EventReducer) (irc.ConversationKey, *irc.ConversationState) {
	var bestKey irc.ConversationKey
	var best *irc.ConversationState
	first := true
	for key, conversation := range reducer.Conversations() {
		if first || conversationKeyLess(key, bestKey) {
			bestKey, best, first = key, conversation, false
		}
	}
	return bestKey, best
}

func conversationKeyLess(left, right irc.ConversationKey) bool {
	if left.NetworkID != right.NetworkID {
		return left.NetworkID < right.NetworkID
	}
	return left.NormalizedTarget < right.NormalizedTarget
}

func stringSlicesEqual(left, right []string) bool {
	if len(left) != len(right) {
		return false
	}
	for index := range left {
		if left[index] != right[index] {
			return false
		}
	}
	return true
}

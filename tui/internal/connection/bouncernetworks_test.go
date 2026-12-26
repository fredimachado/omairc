package connection

import (
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/fredimachado/omairc/tui/internal/controller"
	"github.com/fredimachado/omairc/tui/internal/irc"
	"github.com/fredimachado/omairc/tui/internal/session"
	"github.com/fredimachado/omairc/tui/internal/storage"
)

// The networks behind a bouncer login: a connection and a sidebar section each.
// Every case drives a saved profile over loopbacks, with lines in the order soju
// sends them. Paired with `client/src/controller/tests/bouncernetworks.rs`.

const (
	sojuID       = "network-1"
	sojuLiberaID = "network-1.42"
	sojuOFTCID   = "network-1.43"
)

var bothSojuNetworks = []string{
	"42 name=Libera;host=irc.libera.chat;state=connected",
	"43 name=OFTC;state=connected",
}

type bouncerFixture struct {
	t    *testing.T
	conn *Connection
	ctrl *controller.Controller
	// wires holds each session's transport.
	wires   map[*session.Session]*session.LoopbackTransport
	factory *loopbackFactory
}

// newBouncerFixture is a session-only fixture, or one that saves with store.
func newBouncerFixture(t *testing.T, store *storage.ProfileStore) *bouncerFixture {
	t.Helper()
	ctrl := controller.New()
	factory := &loopbackFactory{}
	conn := New(ctrl, factory.newTransport)
	fixture := &bouncerFixture{t: t, conn: conn, ctrl: ctrl, factory: factory,
		wires: make(map[*session.Session]*session.LoopbackTransport)}
	ctrl.OnBouncerNetworksChanged = conn.SyncBouncerNetworks
	ctrl.OnBouncerEditFinished = conn.FinishBouncerEdit
	if store == nil {
		conn.SetStoredProfiles([]NetworkProfile{sojuProfile()})
	} else {
		ctrl.SetEphemeral(false)
		conn.SetProfileStore(store)
		ctrl.LoadStoredPreferences()
	}
	conn.SetPassword("hunter2")
	return fixture
}

func sojuProfile() NetworkProfile {
	profile := completeProfile(sojuID, "soju.example")
	profile.Name = "Soju"
	profile.Nick = "fred"
	profile.Account = "fred"
	return profile
}

// newListedBouncer is a saved bouncer profile whose control connection is up and
// listed networks.
func newListedBouncer(t *testing.T, networks ...string) *bouncerFixture {
	t.Helper()
	fixture := newBouncerFixture(t, nil)
	fixture.connect(networks...)
	return fixture
}

// newSavedBouncer is a listed bouncer on disk, above a second saved network.
func newSavedBouncer(t *testing.T) *bouncerFixture {
	t.Helper()
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	store := storage.NewProfileStore()
	for _, profile := range []NetworkProfile{sojuProfile(), completeProfile("network-2", "irc.libera.chat")} {
		if status := store.Save(storageProfile(profile)); status != storage.StatusWritten {
			t.Fatalf("Save() = %v", status)
		}
	}
	fixture := newBouncerFixture(t, store)
	fixture.connect(bothSojuNetworks...)
	return fixture
}

func (f *bouncerFixture) connect(networks ...string) {
	f.t.Helper()
	f.apply()
	f.register(sojuID, "")
	f.list(networks...)
}

func (f *bouncerFixture) apply() {
	f.t.Helper()
	if !f.conn.Apply() {
		f.t.Fatal("Apply() = false")
	}
	f.matchWires()
}

// matchWires gives each new transport to its session. Both come up in sidebar
// order: the bouncer, then its networks as listed.
func (f *bouncerFixture) matchWires() {
	f.t.Helper()
	next := len(f.wires)
	for _, networkID := range f.ctrl.NetworkOrder() {
		s := f.ctrl.Session(networkID)
		if s == nil || f.wires[s] != nil {
			continue
		}
		f.wires[s] = f.factory.transports[next]
		next++
	}
	if next != len(f.factory.transports) {
		f.t.Fatalf("%d sessions for %d transports", next, len(f.factory.transports))
	}
}

// wire is the transport of the network's current session.
func (f *bouncerFixture) wire(networkID string) *session.LoopbackTransport {
	f.t.Helper()
	s := f.ctrl.Session(networkID)
	if s == nil {
		f.t.Fatalf("%s has no session", networkID)
	}
	return f.wires[s]
}

func (f *bouncerFixture) inject(networkID, lines string) {
	f.t.Helper()
	f.wire(networkID).InjectBytes([]byte(lines))
	f.matchWires()
}

// register completes the login of one connection, bound to netID unless that is
// empty.
func (f *bouncerFixture) register(networkID, netID string) {
	f.t.Helper()
	f.wire(networkID).CompleteConnect()
	f.inject(networkID, ":soju CAP * LS :sasl=PLAIN batch soju.im/bouncer-networks soju.im/bouncer-networks-notify\r\n"+
		":soju CAP * ACK :soju.im/bouncer-networks\r\n"+
		":soju CAP * ACK :soju.im/bouncer-networks-notify\r\n"+
		":soju CAP * ACK :batch\r\n"+
		":soju CAP * ACK :sasl\r\n"+
		":soju AUTHENTICATE +\r\n"+
		":soju 903 * :ok\r\n"+
		":soju 001 fred :Welcome\r\n"+
		":soju 005 fred BOUNCER_NETID="+netID+" CHANTYPES=# :are supported\r\n"+
		":soju 422 fred :No MOTD\r\n")
}

// list is the control connection's full listing.
func (f *bouncerFixture) list(networks ...string) {
	f.t.Helper()
	lines := ":soju BATCH +1 soju.im/bouncer-networks\r\n"
	for _, network := range networks {
		lines += "@batch=1 :soju BOUNCER NETWORK " + network + "\r\n"
	}
	f.inject(sojuID, lines+":soju BATCH -1\r\n")
}

func (f *bouncerFixture) written(networkID string) []string {
	var lines []string
	for _, frame := range f.wire(networkID).WrittenFrames() {
		lines = append(lines, strings.TrimRight(string(frame), "\r\n"))
	}
	return lines
}

func (f *bouncerFixture) wantOrder(want ...string) {
	f.t.Helper()
	if got := f.ctrl.NetworkOrder(); !slices.Equal(got, want) {
		f.t.Fatalf("NetworkOrder() = %q, want %q", got, want)
	}
}

func (f *bouncerFixture) wantState(networkID string, want session.SessionState) {
	f.t.Helper()
	s := f.ctrl.Session(networkID)
	if s == nil {
		f.t.Fatalf("%s has no session", networkID)
	}
	if got := s.State(); got != want {
		f.t.Fatalf("%s state = %v, want %v", networkID, got, want)
	}
}

func (f *bouncerFixture) wantProblem(networkID, want string) {
	f.t.Helper()
	if got := f.ctrl.NetworkProblem(networkID); got != want {
		f.t.Fatalf("NetworkProblem(%s) = %q, want %q", networkID, got, want)
	}
}

func (f *bouncerFixture) hasConversation(networkID, target string) bool {
	return slices.ContainsFunc(f.ctrl.Conversations(), func(row controller.ConversationSnapshot) bool {
		return row.NetworkID == networkID && row.Conversation == target
	})
}

func TestEachListedNetworkGetsItsOwnBoundConnection(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.wantOrder(sojuID, sojuLiberaID, sojuOFTCID)
	if got := fixture.ctrl.NetworkDisplayName(sojuLiberaID); got != "Libera" {
		t.Fatalf("name = %q", got)
	}
	if slices.ContainsFunc(fixture.written(sojuID), func(line string) bool { return strings.Contains(line, "BIND") }) {
		t.Fatal("the control connection was bound")
	}

	fixture.register(sojuLiberaID, "42")
	fixture.register(sojuOFTCID, "43")
	for networkID, bind := range map[string]string{
		sojuLiberaID: "BOUNCER BIND 42", sojuOFTCID: "BOUNCER BIND 43",
	} {
		written := fixture.written(networkID)
		at := slices.Index(written, bind)
		if at < 0 || written[at+1] != "CAP END" {
			t.Fatalf("%q is not right before CAP END in %q", bind, written)
		}
		// The bouncer's login, with no network named in it: base64 of fred NUL
		// fred NUL hunter2.
		if !slices.Contains(written, "AUTHENTICATE ZnJlZABmcmVkAGh1bnRlcjI=") {
			t.Fatalf("no login in %q", written)
		}
		fixture.wantState(networkID, session.StateRegistered)
	}
	fixture.wantOrder(sojuID, sojuLiberaID, sojuOFTCID)
}

func TestAChildShowsItsOwnChannelsAndLeavesTheProfileAlone(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.ctrl.OnAutojoinChanged = fixture.conn.PersistAutojoin
	fixture.register(sojuLiberaID, "42")
	fixture.inject(sojuLiberaID, ":fred!f@h JOIN #omarchy\r\n")
	if !fixture.hasConversation(sojuLiberaID, "#omarchy") {
		t.Fatalf("conversations = %+v", fixture.ctrl.Conversations())
	}
	if got := fixture.conn.stored; len(got) != 1 {
		t.Fatalf("a child is no saved network: %+v", got)
	}
	if got := fixture.conn.stored[0].AutojoinChannels; len(got) != 0 {
		t.Fatalf("the profile joins %q", got)
	}

	// The bouncer keeps the channels, so a reconnect asks for none.
	fixture.wire(sojuLiberaID).RemoteClose()
	if got := fixture.ctrl.Session(sojuLiberaID).AutojoinChannels(); len(got) != 0 {
		t.Fatalf("the child joins %q", got)
	}
}

func TestAProfileThatNamesItsNetworkStaysOneNetwork(t *testing.T) {
	fixture := newBouncerFixture(t, nil)
	fixture.conn.SetBouncerNetwork("libera")
	fixture.apply()
	fixture.register(sojuID, "42")
	fixture.list(bothSojuNetworks...)
	fixture.wantOrder(sojuID)
}

func TestAddedRemovedAndRenamedNetworksFollowTheBouncer(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.register(sojuLiberaID, "42")
	fixture.inject(sojuLiberaID, ":fred!f@h JOIN #omarchy\r\n")
	fixture.ctrl.SelectConversation(sojuLiberaID, "#omarchy")

	fixture.inject(sojuID, ":soju BOUNCER NETWORK 44 name=Ergo;state=connecting\r\n"+
		":soju BOUNCER NETWORK 43 name=Tilde\r\n"+
		":soju BOUNCER NETWORK 42 *\r\n")
	fixture.wantOrder(sojuID, sojuOFTCID, "network-1.44")
	if got := fixture.ctrl.NetworkDisplayName(sojuOFTCID); got != "Tilde" {
		t.Fatalf("renamed network = %q", got)
	}
	fixture.wantState("network-1.44", session.StateConnecting)
	if fixture.ctrl.Session(sojuLiberaID) != nil {
		t.Fatal("the removed network still has a session")
	}
	if got := fixture.ctrl.Conversations(); len(got) != 0 {
		t.Fatalf("conversations = %+v", got)
	}
	if !fixture.ctrl.ConsoleOpen() || fixture.ctrl.FocusedNetworkID() != sojuID {
		t.Fatalf("%q has the screen, want its bouncer", fixture.ctrl.FocusedNetworkID())
	}

	// What its session had already read cannot bring it back.
	fixture.ctrl.MessageReceived(sojuLiberaID, irc.Message{Command: "PRIVMSG",
		Prefix: &irc.Prefix{Nick: "ana"}, Params: []string{"fred", "late"}})
	fixture.ctrl.StatusEntry(irc.Outcome(sojuLiberaID, "late", time.Now()))
	fixture.wantOrder(sojuID, sojuOFTCID, "network-1.44")
}

func TestLosingTheControlConnectionKeepsTheNetworks(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.register(sojuLiberaID, "42")
	fixture.wire(sojuID).RemoteClose()
	fixture.wantOrder(sojuID, sojuLiberaID, sojuOFTCID)
	fixture.wantState(sojuLiberaID, session.StateRegistered)
}

func TestARelistingReconnectsNothingTheUserDisconnected(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.register(sojuLiberaID, "42")
	fixture.register(sojuOFTCID, "43")
	if !fixture.ctrl.Disconnect(sojuOFTCID) {
		t.Fatal("Disconnect() = false")
	}
	fixture.list(bothSojuNetworks...)
	fixture.wantState(sojuOFTCID, session.StateIdle)
	fixture.wantState(sojuLiberaID, session.StateRegistered)

	// Apply on the bouncer connects what is off, as it does for any network.
	fixture.apply()
	fixture.wantState(sojuOFTCID, session.StateConnecting)
	fixture.wantState(sojuLiberaID, session.StateRegistered)
}

func TestDisconnectingTheBouncerTakesItsNetworksDownUntilItIsStarted(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.register(sojuLiberaID, "42")
	if !fixture.conn.DisconnectSelected() {
		t.Fatal("DisconnectSelected() = false")
	}
	for _, networkID := range []string{sojuID, sojuLiberaID, sojuOFTCID} {
		fixture.wantState(networkID, session.StateIdle)
	}
	if fixture.conn.CanDisconnect() {
		t.Fatal("CanDisconnect() with everything down")
	}

	fixture.apply()
	// It waits for the list.
	fixture.wantState(sojuLiberaID, session.StateIdle)
	fixture.register(sojuID, "")
	fixture.list(bothSojuNetworks...)
	fixture.wantState(sojuLiberaID, session.StateConnecting)

	// The networks are still up when only the control connection is not.
	fixture.inject(sojuID, "ERROR :bye\r\n")
	if !fixture.conn.CanDisconnect() {
		t.Fatal("CanDisconnect() = false while a network is up")
	}
}

func TestANewPasswordRebuildsTheNetworksAndANewLoginDropsThem(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.register(sojuLiberaID, "42")
	first := fixture.wire(sojuLiberaID)
	fixture.conn.SetPassword("changed")
	fixture.apply()
	fixture.register(sojuID, "")
	fixture.list(bothSojuNetworks...)
	if fixture.wire(sojuLiberaID) == first {
		t.Fatal("the network kept the old password's connection")
	}
	fixture.wantState(sojuLiberaID, session.StateConnecting)

	fixture.conn.SetAccount("ana")
	fixture.apply()
	fixture.wantOrder(sojuID)
}

func TestRemovingTheBouncerRemovesItsNetworks(t *testing.T) {
	fixture := newSavedBouncer(t)
	fixture.register(sojuLiberaID, "42")
	fixture.inject(sojuLiberaID, ":ana!a@h PRIVMSG fred :hi\r\n")
	fixture.ctrl.SelectConversation(sojuLiberaID, "ana")
	fixture.ctrl.SetNetworkCollapsed(sojuOFTCID, true)
	fixture.conn.RemoveSelected()
	fixture.wantOrder("network-2")
	if got := fixture.ctrl.SelectedTarget(); got != "" {
		t.Fatalf("%q is still selected", got)
	}
	if got := fixture.ctrl.Conversations(); len(got) != 0 {
		t.Fatalf("conversations = %+v", got)
	}
	text, err := os.ReadFile(storage.ConfigPath())
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(text), sojuID) {
		t.Fatalf("settings still name it:\n%s", text)
	}
}

func TestNetworksStayUnderTheirBouncerAndOnlyTheBouncerMoves(t *testing.T) {
	fixture := newSavedBouncer(t)
	fixture.wantOrder(sojuID, sojuLiberaID, sojuOFTCID, "network-2")
	if fixture.ctrl.MoveNetwork(sojuOFTCID, -1) {
		t.Fatal("a network left its bouncer")
	}
	if !fixture.ctrl.MoveNetwork(sojuID, 1) {
		t.Fatal("the bouncer did not move")
	}
	fixture.wantOrder("network-2", sojuID, sojuLiberaID, sojuOFTCID)
	got := storage.OpenSettings("").StringList("preferences", "networkOrder")
	if !slices.Equal(got, []string{"network-2", sojuID}) {
		t.Fatalf("saved order = %q", got)
	}
}

func TestAFoldedNetworkStaysFoldedBeforeTheBouncerListsItAgain(t *testing.T) {
	fixture := newSavedBouncer(t)
	fixture.ctrl.SetNetworkCollapsed(sojuOFTCID, true)

	// A new launch folds another network before the bouncer has listed any.
	ctrl := controller.New()
	ctrl.SetEphemeral(false)
	ctrl.LoadStoredPreferences()
	ctrl.SetNetworkCollapsed("network-2", true)
	got := storage.OpenSettings("").StringList("preferences", "collapsedNetworks")
	if !slices.Equal(got, []string{"network-2", sojuOFTCID}) {
		t.Fatalf("saved folds = %q", got)
	}
}

func TestANetworkTheBouncerCannotReachSaysWhy(t *testing.T) {
	fixture := newListedBouncer(t, `42 name=Libera;state=disconnected;error=no\sroute`)
	// Our own connection comes first.
	fixture.wantProblem(sojuLiberaID, "")
	fixture.register(sojuLiberaID, "42")
	fixture.wantProblem(sojuLiberaID, "no route")

	for _, step := range []struct{ attributes, want string }{
		{"error=", "Offline"},
		{"state=connecting", "Connecting"},
		{`error=pass\shunter2`, "Connecting"},
		{"state=connected;error=", ""},
	} {
		fixture.inject(sojuID, ":soju BOUNCER NETWORK 42 "+step.attributes+"\r\n")
		fixture.wantProblem(sojuLiberaID, step.want)
	}
}

func TestARefusedBindShowsOnTheNetworkAndIsNotRetried(t *testing.T) {
	fixture := newListedBouncer(t, bothSojuNetworks...)
	fixture.wire(sojuLiberaID).CompleteConnect()
	fixture.inject(sojuLiberaID, ":soju CAP * LS :sasl=PLAIN soju.im/bouncer-networks\r\n"+
		":soju CAP * ACK :soju.im/bouncer-networks\r\n"+
		":soju CAP * ACK :sasl\r\n:soju AUTHENTICATE +\r\n:soju 903 * :ok\r\n"+
		":soju FAIL BOUNCER INVALID_NETID 42 :Unknown network ID\r\n")
	fixture.wantProblem(sojuLiberaID, "Unknown network ID")
	fixture.wantState(sojuLiberaID, session.StateFailed)
}

func TestAChildUsesTheBouncersSettings(t *testing.T) {
	fixture := newListedBouncer(t, "a/b name=Odd", "42 state=connected")
	const odd = "network-1.a_2fb"
	fixture.wantOrder(sojuID, odd, sojuLiberaID)
	if got := fixture.ctrl.NetworkDisplayName(sojuLiberaID); got != "42" {
		t.Fatalf("a nameless network shows %q, want its id", got)
	}
	if got := fixture.ctrl.ProfileNetwork(odd); got != sojuID {
		t.Fatalf("ProfileNetwork() = %q", got)
	}
	if got := fixture.ctrl.ProfileNetwork("network-9"); got != "network-9" {
		t.Fatalf("ProfileNetwork() = %q", got)
	}
	if !fixture.ctrl.Disconnect(odd) {
		t.Fatal("Disconnect() = false")
	}
	fixture.wantState(odd, session.StateIdle)
	fixture.wantState(sojuID, session.StateRegistered)
}

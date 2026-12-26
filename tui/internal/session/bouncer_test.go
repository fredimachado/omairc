package session

import (
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/fredimachado/omairc/tui/internal/irc"
)

// These cases are paired with `client/src/session/tests/bouncer.rs`.

// newBoundBouncerFixture registers on a bouncer, bound to network 42, with two
// networks in the first listing.
func newBoundBouncerFixture(t *testing.T) *sessionFixture {
	t.Helper()
	config := sessionTestConfig(sessionTestNetworkID)
	config.AutojoinChannels = nil
	fixture := newSessionFixture(t, config)
	fixture.connectTLS()
	fixture.inject(":soju CAP omairc LS :batch soju.im/bouncer-networks soju.im/bouncer-networks-notify\r\n" +
		":soju CAP omairc ACK :soju.im/bouncer-networks\r\n" +
		":soju CAP omairc ACK :soju.im/bouncer-networks-notify\r\n" +
		":soju CAP omairc ACK :batch\r\n" +
		":soju 001 omairc :Welcome\r\n" +
		":soju 005 omairc BOUNCER_NETID=42 :are supported\r\n" +
		":soju BATCH +1 soju.im/bouncer-networks\r\n" +
		"@batch=1 :soju BOUNCER NETWORK 42 name=Libera;state=connected;pass=hunter2\r\n" +
		"@batch=1 :soju BOUNCER NETWORK 43 name=OFTC;state=disconnected\r\n" +
		":soju BATCH -1\r\n")
	return fixture
}

func assertBouncerNames(t *testing.T, fixture *sessionFixture, want string) {
	t.Helper()
	var names []string
	for _, network := range fixture.session.BouncerNetworks() {
		names = append(names, network.Name)
	}
	if got := strings.Join(names, " "); got != want {
		t.Fatalf("networks = %q, want %q", got, want)
	}
}

func TestBothBouncerCapsAreRequestedOnTheirOwnLines(t *testing.T) {
	fixture := newBoundBouncerFixture(t)
	for _, frame := range []string{
		"CAP REQ :soju.im/bouncer-networks\r\n",
		"CAP REQ :soju.im/bouncer-networks-notify\r\n",
	} {
		if !fixture.wrote(frame) {
			t.Errorf("%q was not sent", frame)
		}
	}
}

func TestBouncerListingFillsTheTableAndTheNextOneReplacesIt(t *testing.T) {
	fixture := newBoundBouncerFixture(t)
	assertBouncerNames(t, fixture, "Libera OFTC")
	fixture.inject(":soju BATCH +2 soju.im/bouncer-networks\r\n" +
		"@batch=2 :soju BOUNCER NETWORK 44 name=Ergo\r\n")
	// An open listing changes nothing yet.
	assertBouncerNames(t, fixture, "Libera OFTC")
	fixture.inject(":soju BATCH -2\r\n")
	assertBouncerNames(t, fixture, "Ergo")
}

func TestBouncerPushedChangesUpdateAndRemoveNetworks(t *testing.T) {
	fixture := newBoundBouncerFixture(t)
	fixture.inject(":soju BOUNCER NETWORK 43 state=connecting\r\n" +
		":soju BOUNCER NETWORK 42 *\r\n")
	got := fixture.session.BouncerNetworks()
	want := irc.BouncerNetwork{NetID: "43", Name: "OFTC", State: irc.BouncerNetworkConnecting}
	if len(got) != 1 || got[0] != want {
		t.Fatalf("networks = %+v", got)
	}
}

func TestStatusReportsOnlyTheBoundBouncerNetworkComingAndGoing(t *testing.T) {
	fixture := newBoundBouncerFixture(t)
	fixture.inject(":soju BOUNCER NETWORK 42 state=disconnected\r\n" +
		":soju BOUNCER NETWORK 42 error=timeout\r\n" +
		":soju BOUNCER NETWORK 43 state=connected\r\n" +
		":soju BOUNCER NETWORK 42 state=connected;error=\r\n" +
		":soju BOUNCER NETWORK 42 state=connected\r\n" +
		":soju BOUNCER NETWORK 42 error=reset\r\n" +
		":soju BOUNCER NETWORK 42 state=disconnected\r\n")
	// soju explains the last one itself, in a notice.
	want := []string{"Bouncer disconnected from Libera", "Bouncer connected to Libera"}
	if got := statusTextsOfLabel(fixture.handler, "bouncer"); !slices.Equal(got, want) {
		t.Fatalf("status = %q, want %q", got, want)
	}
}

func TestBouncerPasswordNeverReachesStatusOrTheTranslator(t *testing.T) {
	fixture := newBoundBouncerFixture(t)
	fixture.inject(":soju BOUNCER NETWORK 42 pass=hunter2\r\n" +
		":soju FAIL BOUNCER INVALID_ATTRIBUTE ADDNETWORK * pass :hunter2 is too short\r\n" +
		":soju FAIL BOUNCER UNKNOWN_ERROR ADDNETWORK :Could not use pass=hunter2\r\n" +
		":soju BOUNCER NETWORK 42 pass=hunter2\x00\r\n" +
		":soju FAIL BOUNCER INVALID_NETID DELNETWORK 9 :Network not found\r\n")
	if fixture.handler.anyFieldContains("hunter2") {
		t.Fatalf("status shows the password: %q", fixture.handler.statusTexts())
	}
	if !slices.Contains(fixture.handler.statusTexts(), "Network not found") {
		t.Fatalf("status = %q", fixture.handler.statusTexts())
	}
	malformed := false
	for _, recorded := range fixture.handler.errors {
		malformed = malformed || strings.Contains(recorded.message, "Malformed IRC")
		if strings.Contains(recorded.message, "hunter2") {
			t.Errorf("error shows the password: %q", recorded.message)
		}
	}
	if !malformed {
		t.Error("the broken line must be reported")
	}
	for _, message := range fixture.handler.messages {
		if message.Command == "BOUNCER" {
			t.Errorf("a BOUNCER line reached the translator: %+v", message)
		}
	}
	if got := fixture.session.BouncerNetworks(); !got[0].HasPassword {
		t.Errorf("networks = %+v", got)
	}
}

func TestBouncerTableIsDroppedWithTheCapAndWithTheConnection(t *testing.T) {
	fixture := newBoundBouncerFixture(t)
	fixture.inject(":soju CAP omairc DEL :soju.im/bouncer-networks\r\n")
	assertBouncerNames(t, fixture, "")
	// A line without the cap is ignored.
	fixture.inject(":soju BOUNCER NETWORK 42 name=Libera\r\n")
	assertBouncerNames(t, fixture, "")

	fixture = newBoundBouncerFixture(t)
	fixture.reconnectRegistered()
	assertBouncerNames(t, fixture, "")
}

// bouncerLoginConfig can bind: an account secret, and a network when netID names
// one.
func bouncerLoginConfig(netID string) SessionConfig {
	config := sessionTestConfig(sessionTestNetworkID)
	config.AutojoinChannels = nil
	config.Password = "secret"
	config.BouncerNetID = netID
	return config
}

// newNegotiatedBouncer logs in with SASL and stops just before the welcome.
func newNegotiatedBouncer(t *testing.T, config SessionConfig, caps ...string) *sessionFixture {
	t.Helper()
	fixture := newSessionFixture(t, config)
	fixture.connectTLS()
	fixture.inject(":soju CAP omairc LS :sasl=PLAIN " + strings.Join(caps, " ") + "\r\n")
	for _, name := range caps {
		fixture.inject(":soju CAP omairc ACK :" + name + "\r\n")
	}
	fixture.inject(":soju CAP omairc ACK :sasl\r\n:soju AUTHENTICATE +\r\n:soju 903 omairc :ok\r\n")
	return fixture
}

var bothBouncerCaps = []string{"batch", "soju.im/bouncer-networks", "soju.im/bouncer-networks-notify"}

const bouncerListing = ":soju BATCH +1 soju.im/bouncer-networks\r\n" +
	"@batch=1 :soju BOUNCER NETWORK 42 name=Libera\r\n" +
	"@batch=1 :soju BOUNCER NETWORK 43 name=OFTC\r\n" +
	":soju BATCH -1\r\n"

// assertBouncerLists checks the names in every BouncerNetworksChanged so far.
func assertBouncerLists(t *testing.T, fixture *sessionFixture, want ...string) {
	t.Helper()
	var got []string
	for _, networks := range fixture.handler.bouncerLists {
		var names []string
		for _, network := range networks {
			names = append(names, network.Name)
		}
		got = append(got, strings.Join(names, " "))
	}
	if !slices.Equal(got, want) {
		t.Fatalf("lists = %q, want %q", got, want)
	}
}

func assertBindUnavailable(t *testing.T, fixture *sessionFixture) {
	t.Helper()
	if fixture.wrote("CAP END\r\n") {
		t.Error("CAP END was sent")
	}
	if got := fixture.handler.errors; len(got) != 1 || got[0].message != BindUnavailableMessage {
		t.Errorf("errors = %+v", got)
	}
	if fixture.handler.registered != 0 {
		t.Error("the session registered")
	}
}

func countFrames(fixture *sessionFixture, needle string) int {
	count := 0
	for _, frame := range fixture.frames() {
		if strings.Contains(frame, needle) {
			count++
		}
	}
	return count
}

func TestABoundSessionBindsAfterSASLAndBeforeCapEnd(t *testing.T) {
	fixture := newNegotiatedBouncer(t, bouncerLoginConfig("42"), bothBouncerCaps...)
	login := -1
	for index, frame := range fixture.frames() {
		if strings.HasPrefix(frame, "AUTHENTICATE ") {
			login = index
		}
	}
	bind := slices.Index(fixture.frames(), "BOUNCER BIND 42\r\n")
	end := slices.Index(fixture.frames(), "CAP END\r\n")
	if login < 0 || login >= bind || bind+1 != end {
		t.Fatalf("login %d, bind %d, CAP END %d in %q", login, bind, end, fixture.frames())
	}

	fixture.inject(":soju 001 omairc :Welcome\r\n:soju 005 omairc BOUNCER_NETID=42 :are supported\r\n")
	if got := fixture.session.State(); got != StateRegistered {
		t.Fatalf("state = %v", got)
	}
	fixture.inject(":soju CAP omairc NEW :setname\r\n:soju CAP omairc ACK :setname\r\n")
	if got := countFrames(fixture, "BIND"); got != 1 {
		t.Fatalf("%d binds: a registered connection cannot bind again", got)
	}
}

func TestAnUnboundSessionNeverBinds(t *testing.T) {
	fixture := newNegotiatedBouncer(t, bouncerLoginConfig(""), bothBouncerCaps...)
	if !fixture.wrote("CAP END\r\n") || countFrames(fixture, "BOUNCER ") != 0 {
		t.Fatalf("frames = %q", fixture.frames())
	}
}

func TestABoundSessionDoesNotRegisterWithoutTheCapOrTheLogin(t *testing.T) {
	// The server has no bouncer cap.
	assertBindUnavailable(t, newNegotiatedBouncer(t, bouncerLoginConfig("42"), "batch"))

	// No secret, so no SASL login.
	config := bouncerLoginConfig("42")
	config.Password = ""
	fixture := newSessionFixture(t, config)
	fixture.connectTLS()
	fixture.inject(":soju CAP omairc LS :soju.im/bouncer-networks\r\n" +
		":soju CAP omairc ACK :soju.im/bouncer-networks\r\n")
	assertBindUnavailable(t, fixture)

	// No CAP at all, so the server registers it straight away.
	fixture = newSessionFixture(t, bouncerLoginConfig("42"))
	fixture.connectTLS()
	fixture.inject(":irc 421 omairc CAP :Unknown command\r\n:irc 001 omairc :Welcome\r\n")
	assertBindUnavailable(t, fixture)
}

func TestARefusedBindFailsTheSessionForGood(t *testing.T) {
	for reply, want := range map[string]string{
		"INVALID_NETID 42 :Unknown network ID":      "Unknown network ID",
		"UNKNOWN_ERROR BIND :pass hunter2 is wrong": "The bouncer refused this network",
	} {
		fixture := newNegotiatedBouncer(t, bouncerLoginConfig("42"), bothBouncerCaps...)
		fixture.inject(":soju FAIL BOUNCER " + reply + "\r\n:soju 001 omairc :Welcome\r\n")
		got := fixture.handler.errors
		if len(got) != 1 || got[0].kind != ErrorRegistration || got[0].message != want {
			t.Errorf("errors = %+v, want %q", got, want)
		}
		if state := fixture.session.State(); state != StateFailed {
			t.Errorf("state = %v", state)
		}
		if fixture.handler.registered != 0 || len(fixture.handler.reconnects) != 0 {
			t.Error("the session registered or retried")
		}
	}
}

func TestAnUnboundSessionReportsTheListingAndEachChange(t *testing.T) {
	fixture := newNegotiatedBouncer(t, bouncerLoginConfig(""), bothBouncerCaps...)
	fixture.inject(":soju 001 omairc :Welcome\r\n:soju BOUNCER NETWORK 41 name=Early\r\n")
	// A partial table is not the list.
	assertBouncerLists(t, fixture)

	fixture.inject(bouncerListing)
	fixture.inject(":soju BOUNCER NETWORK 43 name=Ergo\r\n" +
		":soju BOUNCER NETWORK 43 name=Ergo\r\n" +
		":soju BOUNCER NETWORK 42 *\r\n")
	assertBouncerLists(t, fixture, "Libera OFTC", "Libera Ergo", "Ergo")

	// Losing the cap or the connection says nothing.
	fixture.inject(":soju CAP omairc DEL :soju.im/bouncer-networks\r\n")
	fixture.reconnectRegistered()
	assertBouncerLists(t, fixture, "Libera OFTC", "Libera Ergo", "Ergo")
}

func TestABoundSessionDoesNotReportTheListing(t *testing.T) {
	fixture := newNegotiatedBouncer(t, bouncerLoginConfig("42"), bothBouncerCaps...)
	fixture.inject(":soju 001 omairc :Welcome\r\n" + bouncerListing)
	assertBouncerLists(t, fixture)

	// An account/network login, which the server bound.
	fixture = newNegotiatedBouncer(t, bouncerLoginConfig(""), bothBouncerCaps...)
	fixture.inject(":soju 001 omairc :Welcome\r\n" +
		":soju 005 omairc BOUNCER_NETID=42 :are supported\r\n" + bouncerListing)
	assertBouncerLists(t, fixture)
}

func TestTheListingIsRequestedOnlyWhenTheServerWillNotSendIt(t *testing.T) {
	const welcome = ":soju 001 omairc :Welcome\r\n:soju 422 omairc :No MOTD\r\n"
	assertAsks := func(fixture *sessionFixture, want int, why string) {
		t.Helper()
		if got := countFrames(fixture, "LISTNETWORKS"); got != want {
			t.Fatalf("%d requests, want %d: %s", got, want, why)
		}
	}

	fixture := newNegotiatedBouncer(t, bouncerLoginConfig(""), bothBouncerCaps...)
	fixture.inject(welcome)
	assertAsks(fixture, 0, "notify sends it unasked")

	fixture = newNegotiatedBouncer(t, bouncerLoginConfig(""), bothBouncerCaps[:2]...)
	fixture.inject(welcome)
	assertAsks(fixture, 1, "nothing sends it unasked")
	fixture.inject(bouncerListing)
	assertBouncerLists(t, fixture, "Libera OFTC")
	fixture.inject(":soju 422 omairc :No MOTD\r\n")
	assertAsks(fixture, 1, "a later /motd does not ask again")

	fixture = newNegotiatedBouncer(t, bouncerLoginConfig("42"), bothBouncerCaps[:2]...)
	fixture.inject(welcome)
	assertAsks(fixture, 0, "a bound connection does not manage the login")
}

// newBouncerControl is a registered control connection that has the list.
func newBouncerControl(t *testing.T, caps ...string) *sessionFixture {
	t.Helper()
	fixture := newNegotiatedBouncer(t, bouncerLoginConfig(""), caps...)
	fixture.inject(":soju 001 omairc :Welcome\r\n")
	fixture.inject(bouncerListing)
	return fixture
}

// addBouncerEdit adds a network called name, with the server password "hunter; 2".
func addBouncerEdit(name string) irc.BouncerEdit {
	password := "hunter; 2"
	return irc.BouncerEdit{Subcommand: irc.BouncerAdd, Attributes: irc.BouncerAttributesBetween(nil,
		irc.BouncerNetwork{Name: name, Host: "irc.ergo.chat"}, &password)}
}

func sendBouncerEdit(t *testing.T, fixture *sessionFixture, edit irc.BouncerEdit, want string) {
	t.Helper()
	if got := fixture.session.EditBouncer(edit); got != want {
		t.Fatalf("EditBouncer() = %q, want %q", got, want)
	}
}

func assertLastBouncerAnswer(t *testing.T, fixture *sessionFixture, count int, want string) {
	t.Helper()
	got := fixture.handler.bouncerAnswers
	if len(got) != count || count > 0 && got[count-1] != want {
		t.Fatalf("answers = %q, want %d ending with %q", got, count, want)
	}
}

func TestAnEditGoesOutAndEndsWithTheBouncersAnswer(t *testing.T) {
	fixture := newBouncerControl(t, bothBouncerCaps...)
	rename := irc.BouncerAttributesBetween(&irc.BouncerNetwork{}, irc.BouncerNetwork{Name: "Libera Chat"}, nil)
	for index, test := range []struct {
		edit               irc.BouncerEdit
		sent, answer, want string
	}{
		{addBouncerEdit("Ergo"), `ADDNETWORK host=irc.ergo.chat;port=6697;tls=1;name=Ergo;pass=hunter\:\s2`, "ADDNETWORK 44", "44|"},
		{irc.BouncerEdit{Subcommand: irc.BouncerChange, NetID: "42", Attributes: rename},
			`CHANGENETWORK 42 name=Libera\sChat`, "CHANGENETWORK 42", "42|"},
		{irc.BouncerEdit{Subcommand: irc.BouncerDelete, NetID: "42"}, "DELNETWORK 42", "DELNETWORK 42", "42|"},
	} {
		sendBouncerEdit(t, fixture, test.edit, "")
		if frames := fixture.frames(); frames[len(frames)-1] != "BOUNCER "+test.sent+"\r\n" {
			t.Fatalf("sent %q, want %q", frames[len(frames)-1], test.sent)
		}
		sendBouncerEdit(t, fixture, addBouncerEdit("Other"), EditBusyMessage)
		// A pushed change is no answer.
		fixture.inject(":soju BOUNCER NETWORK 43 state=connected\r\n")
		if got := fixture.handler.bouncerAnswers; len(got) != index {
			t.Fatalf("answers = %q", got)
		}
		fixture.inject(":soju BOUNCER " + test.answer + "\r\n")
		assertLastBouncerAnswer(t, fixture, index+1, test.want)
	}
	if fixture.wrote("BOUNCER LISTNETWORKS\r\n") {
		t.Fatal("asked for the list although the server pushes its changes")
	}
}

func TestARefusedEditSaysWhyAndNeverShowsThePassword(t *testing.T) {
	fixture := newBouncerControl(t, bothBouncerCaps...)
	for index, test := range [][2]string{
		{"UNKNOWN_ERROR ADDNETWORK :Failed to create network: name taken", "Failed to create network: name taken"},
		{"NEED_ATTRIBUTE ADDNETWORK host :Missing host", "Missing host"},
		{"UNKNOWN_ERROR ADDNETWORK :Bad value hunter; 2", EditRefusedMessage},
		{`INVALID_ATTRIBUTE ADDNETWORK pass hunter\:\s2 :No`, EditRefusedMessage},
	} {
		sendBouncerEdit(t, fixture, addBouncerEdit("Ergo"), "")
		fixture.inject(":soju FAIL BOUNCER INVALID_NETID DELNETWORK 9 :Not this one\r\n")
		if got := fixture.handler.bouncerAnswers; len(got) != index {
			t.Fatalf("answers = %q", got)
		}
		fixture.inject(":soju FAIL BOUNCER " + test[0] + "\r\n")
		assertLastBouncerAnswer(t, fixture, index+1, "|"+test[1])
	}
	for _, entry := range fixture.handler.status {
		if strings.Contains(entry.Label(), "hunter") {
			t.Errorf("Status shows %q", entry.Label())
		}
	}
}

func TestAnEditEndsWhenTheBouncerGoesQuietOrAway(t *testing.T) {
	fixture := newBouncerControl(t, bothBouncerCaps...)
	sendBouncerEdit(t, fixture, addBouncerEdit("Ergo"), "")
	fixture.clock.Advance(45000 * time.Millisecond)
	assertLastBouncerAnswer(t, fixture, 1, "|"+EditUnansweredMessage)
	// A late answer is for nothing.
	fixture.inject(":soju BOUNCER ADDNETWORK 44\r\n")
	assertLastBouncerAnswer(t, fixture, 1, "|"+EditUnansweredMessage)

	sendBouncerEdit(t, fixture, addBouncerEdit("Ergo"), "")
	fixture.transport.RemoteClose()
	assertLastBouncerAnswer(t, fixture, 2, "|"+EditCutOffMessage)
}

func TestOnlyAConnectedControlConnectionTakesAnEdit(t *testing.T) {
	bound := newNegotiatedBouncer(t, bouncerLoginConfig("42"), bothBouncerCaps...)
	bound.inject(":soju 001 omairc :Welcome\r\n")
	early := newNegotiatedBouncer(t, bouncerLoginConfig(""), bothBouncerCaps...)
	plain := newBouncerControl(t, "batch")
	for _, fixture := range []*sessionFixture{bound, early, plain} {
		sendBouncerEdit(t, fixture, addBouncerEdit("Ergo"), EditUnavailableMessage)
		if countFrames(fixture, "ADDNETWORK") != 0 {
			t.Fatalf("frames = %q", fixture.frames())
		}
	}
	fixture := newBouncerControl(t, bothBouncerCaps...)
	sendBouncerEdit(t, fixture, addBouncerEdit(strings.Repeat("x", 600)), EditTooLongMessage)
	assertLastBouncerAnswer(t, fixture, 0, "")
}

func TestAServerThatPushesNothingIsAskedForTheListAfterAnEdit(t *testing.T) {
	fixture := newBouncerControl(t, "batch", "soju.im/bouncer-networks")
	before := countFrames(fixture, "LISTNETWORKS")
	sendBouncerEdit(t, fixture, addBouncerEdit("Ergo"), "")
	fixture.inject(":soju BOUNCER ADDNETWORK 44\r\n")
	if got := countFrames(fixture, "LISTNETWORKS"); got != before+1 {
		t.Fatalf("%d requests, want %d", got, before+1)
	}
}

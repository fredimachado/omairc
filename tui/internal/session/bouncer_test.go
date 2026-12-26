package session

import (
	"slices"
	"strings"
	"testing"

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

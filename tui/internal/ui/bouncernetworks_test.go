package ui

import (
	"slices"
	"strings"
	"testing"

	tea "charm.land/bubbletea/v2"

	"github.com/fredimachado/omairc/tui/internal/connection"
	"github.com/fredimachado/omairc/tui/internal/controller"
	"github.com/fredimachado/omairc/tui/internal/irc"
	"github.com/fredimachado/omairc/tui/internal/session"
	"github.com/fredimachado/omairc/tui/internal/storage"
)

// bouncerModel is a shell over one saved network and a bouncer with two networks
// behind it.
func bouncerModel(t *testing.T) *Model {
	t.Helper()
	ctrl := controller.New()
	conn := connection.New(ctrl, func() session.Transport { return session.NewLoopbackTransport() })
	conn.SetStoredProfiles([]connection.NetworkProfile{
		storedProfile("net-a", "irc.a.example"), storedProfile("soju", "soju.example"),
	})
	m := New(ctrl, conn)
	updated, _ := m.Update(tea.WindowSizeMsg{Width: 118, Height: 40})
	conn.Select("soju")
	if !conn.Apply() {
		t.Fatal("Apply() = false")
	}
	conn.Select("net-a")
	conn.SyncBouncerNetworks("soju", []irc.BouncerNetwork{
		{NetID: "42", Name: "Libera", State: irc.BouncerNetworkConnected},
		{NetID: "43", Name: "OFTC", State: irc.BouncerNetworkConnected},
	})
	return updated.(*Model)
}

func TestBouncerNetworksAreSidebarSections(t *testing.T) {
	m := bouncerModel(t)
	var headers []string
	for _, line := range strings.Split(m.sidebarView(30, 30), "\n") {
		if text := strings.TrimSpace(plainLine(line)); strings.HasPrefix(text, "▾ ") {
			headers = append(headers, strings.TrimPrefix(text, "▾ "))
		}
	}
	at := slices.Index(headers, "Libera")
	if at < 0 || at+1 >= len(headers) || headers[at+1] != "OFTC" {
		t.Fatalf("headers = %q", headers)
	}
}

func TestConnectOnABouncerNetworkOpensItsOwnSettings(t *testing.T) {
	m := bouncerModel(t)
	m.sidebarNetworkFocusID = "soju.43"
	m.openConnect()
	if got := m.conn.SelectedNetworkID(); got != "soju.43" {
		t.Fatalf("Connect opened on %q", got)
	}
	card := plainLine(strings.Join(m.connectCardContent(80).lines, "\n"))
	for _, want := range []string{"  ▸ OFTC", "Server password", "soju.example: Connected"} {
		if !strings.Contains(strings.ToLower(card), strings.ToLower(want)) {
			t.Errorf("no %q in\n%s", want, card)
		}
	}
	for _, unwanted := range []string{"Autojoin", "NickServ", "Account", "Disconnect"} {
		if strings.Contains(card, unwanted) {
			t.Errorf("%q in\n%s", unwanted, card)
		}
	}
}

func TestTheRailAddsToABouncerUnderItsNetworks(t *testing.T) {
	m := bouncerModel(t)
	m.openConnect()
	card := plainLine(strings.Join(m.connectCardContent(80).lines, "\n"))
	last, add := strings.Index(card, "OFTC"), strings.Index(card, "    + Add to ")
	if last < 0 || add < last || strings.Index(card, "  + Add network") < add {
		t.Fatalf("card =\n%s", card)
	}
	for _, stop := range m.railStops() {
		if stop.kind == stopAddBouncerNetwork {
			m.sheet.focus = stop
		}
	}
	m = press(t, m, tea.KeyPressMsg{Code: tea.KeyEnter})
	if m.conn.Behind() != "soju" || !m.stopFocused(connectStop{kind: stopField, index: int(fieldName)}) {
		t.Fatalf("behind %q, focus %+v", m.conn.Behind(), m.sheet.focus)
	}
}

func TestRemovingABouncerNetworkAsksFirst(t *testing.T) {
	m := bouncerModel(t)
	m.sidebarNetworkFocusID = "soju.43"
	m.openConnect()
	remove := connectStop{kind: stopFooter, index: int(footerRemove)}
	m.sheet.focus = remove
	m = press(t, m, tea.KeyPressMsg{Code: tea.KeyEnter})
	if footer := plainLine(m.connectFooterLine()); !strings.Contains(footer, "Remove OFTC?") {
		t.Fatalf("footer = %q", footer)
	}
	if notice := m.conn.BouncerNotice(); notice != "" {
		t.Fatalf("one press sent it: %q", notice)
	}
	m = press(t, m, tea.KeyPressMsg{Code: tea.KeyTab})
	m.sheet.focus = remove
	m = press(t, m, tea.KeyPressMsg{Code: tea.KeyEnter})
	if notice := m.conn.BouncerNotice(); notice != "" {
		t.Fatalf("moving away left it armed: %q", notice)
	}
	m = press(t, m, tea.KeyPressMsg{Code: tea.KeyEnter})
	// The test bouncer never connected, so the second press is refused with a reason.
	if got := m.conn.BouncerNotice(); got != session.EditUnavailableMessage {
		t.Fatalf("notice = %q", got)
	}
}

func TestTheSheetFollowsABouncerNetworkThatLeaves(t *testing.T) {
	m := bouncerModel(t)
	m.sidebarNetworkFocusID = "soju.43"
	m.openConnect()
	m.focusField(fieldName)
	m.syncSheetField()
	m.conn.SyncBouncerNetworks("soju", []irc.BouncerNetwork{{NetID: "43", Name: "Tilde"}})
	m.Update(NotifyMsg{})
	if got := m.sheet.input.Value(); got != "Tilde" {
		t.Fatalf("the field shows %q", got)
	}
	m.conn.SyncBouncerNetworks("soju", nil)
	m.Update(NotifyMsg{})
	rows := m.conn.Networks()
	if m.sheet.focus.kind != stopNetwork || rows[m.sheet.focus.index].NetworkID != "soju" {
		t.Fatalf("focus = %+v", m.sheet.focus)
	}
}

// acceptingStore is a credential store that saves whatever it is given.
type acceptingStore struct{}

func (acceptingStore) Read(storage.CredentialKey) storage.CredentialResult {
	return storage.CredentialResult{State: storage.CredentialMissing}
}

func (acceptingStore) Write(storage.CredentialKey, string) storage.CredentialResult {
	return storage.CredentialResult{State: storage.CredentialAvailable}
}

func (acceptingStore) Remove(storage.CredentialKey) storage.CredentialResult {
	return storage.CredentialResult{State: storage.CredentialAvailable}
}

func TestAPastedPasswordIsTaken(t *testing.T) {
	m := bouncerModel(t)
	m.conn.SetCredentialStore(acceptingStore{})
	m.conn.Select("soju")
	m.connectOpen = true
	m.focusField(fieldServerPassword)
	m.syncSheetField()
	m.Update(tea.PasteMsg{Content: "hunter2"})
	m = press(t, m, tea.KeyPressMsg{Code: tea.KeyTab})
	if !m.conn.PasswordSet() {
		t.Fatal("the pasted password is gone")
	}
}

func TestWalkingPastASavedPasswordKeepsIt(t *testing.T) {
	m := bouncerModel(t)
	m.conn.SetCredentialStore(acceptingStore{})
	m.conn.Select("soju")
	m.conn.SetPassword("hunter2")
	m.conn.Apply()
	m.connectOpen = true
	m.focusField(fieldServerPassword)
	m.syncSheetField()
	for _, code := range []rune{tea.KeyLeft, tea.KeyTab} {
		m = press(t, m, tea.KeyPressMsg{Code: code})
	}
	if !m.conn.PasswordSet() {
		t.Fatal("walking past the field cleared the password")
	}
}

func TestHeaderFocusLeavesWithItsBouncerNetwork(t *testing.T) {
	m := bouncerModel(t)
	m.sidebarNetworkFocusID = "soju.43"
	m.Update(NotifyMsg{})
	if m.sidebarNetworkFocusID != "soju.43" {
		t.Fatal("focus left a network that is still there")
	}
	m.conn.SyncBouncerNetworks("soju", nil)
	m.Update(NotifyMsg{})
	if m.sidebarNetworkFocusID != "" {
		t.Fatalf("focus stayed on %q", m.sidebarNetworkFocusID)
	}
}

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

func TestConnectOnABouncerNetworkOpensTheBouncersSettings(t *testing.T) {
	m := bouncerModel(t)
	m.sidebarNetworkFocusID = "soju.43"
	m.openConnect()
	if got := m.conn.SelectedNetworkID(); got != "soju" {
		t.Fatalf("Connect opened on %q", got)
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

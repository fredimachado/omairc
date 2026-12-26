package session

import (
	"strings"

	"github.com/fredimachado/omairc/tui/internal/irc"
)

// soju.im/bouncer-networks on one connection: the listing batch, the changes the
// server pushes, and the Status lines soju leaves to the client. It mirrors
// `client/src/session/bouncer.rs`.

// BouncerNetworks returns the networks the bouncer behind this login listed. It
// is empty when the server is not a bouncer that offers
// soju.im/bouncer-networks.
func (s *Session) BouncerNetworks() []irc.BouncerNetwork {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.bouncerNetworks.Networks()
}

func (s *Session) bouncerEnabledLocked() bool {
	return s.capabilities.Enabled().Contains(irc.CapabilityBouncerNetworks)
}

// isBouncerListingLocked reports whether a batch is a full listing: the initial
// snapshot, or a LISTNETWORKS reply.
func (s *Session) isBouncerListingLocked(batchType string) bool {
	return strings.EqualFold(batchType, irc.BouncerNetworksType) && s.bouncerEnabledLocked()
}

// handleBouncerLocked handles a BOUNCER line outside a listing. No BOUNCER line
// goes further than this: its attributes can hold a password.
func (s *Session) handleBouncerLocked(message irc.Message) {
	if !s.bouncerEnabledLocked() {
		return
	}
	before, known := s.boundNetworkLocked()
	s.bouncerNetworks.Apply(message)
	after, ok := s.boundNetworkLocked()
	if !known || !ok || before.State == after.State {
		return
	}
	s.noteBoundNetworkStateLocked(after)
}

// boundNetworkLocked is the network this connection is bound to, if the table
// has it.
func (s *Session) boundNetworkLocked() (irc.BouncerNetwork, bool) {
	return s.bouncerNetworks.Find(s.features.BouncerNetID())
}

// noteBoundNetworkStateLocked says on Status that the bound network came up or
// went down. soju sends a notice for that, but not to a client that enabled
// soju.im/bouncer-networks. It still sends the notice for a failure, and the
// error attribute before the state, so a network that went down with an error is
// not reported twice.
func (s *Session) noteBoundNetworkStateLocked(network irc.BouncerNetwork) {
	what := ""
	switch network.State {
	case irc.BouncerNetworkConnected:
		what = "Bouncer connected to "
	case irc.BouncerNetworkDisconnected:
		if network.Error != "" {
			return
		}
		what = "Bouncer disconnected from "
	default:
		return
	}
	name := network.Name
	if name == "" {
		name = s.config.resolvedName()
	}
	entry := irc.Lifecycle(s.config.NetworkID, irc.LogSeverityInfo, "bouncer",
		what+name, s.clock.Now())
	s.emit(func(handler Handler) { handler.StatusEntry(entry) })
}

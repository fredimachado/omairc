package session

import (
	"slices"
	"strings"

	"github.com/fredimachado/omairc/tui/internal/irc"
)

// BindUnavailableMessage is the network-row text when a connection could not be
// bound to its bouncer network.
const BindUnavailableMessage = "The bouncer did not offer its networks"

// soju.im/bouncer-networks on one connection: binding to a network, the listing
// batch, the changes the server pushes, and the Status lines soju leaves to the client. It mirrors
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
	table := s.bouncerNetworks.Networks()
	s.bouncerNetworks.Apply(message)
	after, ok := s.boundNetworkLocked()
	if known && ok && before.State != after.State {
		s.noteBoundNetworkStateLocked(after)
	}
	if !slices.Equal(table, s.bouncerNetworks.Networks()) {
		s.publishBouncerNetworksLocked()
	}
}

// takeBouncerListingLocked takes a full listing, which replaces everything the
// table held.
func (s *Session) takeBouncerListingLocked(networks irc.BouncerNetworks) {
	s.bouncerNetworks = networks
	s.bouncerListed = true
	s.publishBouncerNetworksLocked()
}

func (s *Session) forgetBouncerNetworksLocked() {
	s.bouncerNetworks = irc.BouncerNetworks{}
	s.bouncerListed = false
}

// requestBouncerListingLocked asks for the listing once, for a server that did
// not send it unasked.
func (s *Session) requestBouncerListingLocked() {
	if s.isBouncerControlLocked() && !s.bouncerListed && s.bouncerEnabledLocked() {
		s.sendCommandLocked("BOUNCER LISTNETWORKS", "")
	}
}

// isBouncerControlLocked reports whether this connection is bound to no
// network, so it speaks for the whole login. An account/network SASL login is
// bound by the server, which says so in 005.
func (s *Session) isBouncerControlLocked() bool {
	return s.config.BouncerNetID == "" && s.features.BouncerNetID() == ""
}

func (s *Session) publishBouncerNetworksLocked() {
	if !s.bouncerListed || !s.isBouncerControlLocked() {
		return
	}
	networkID := s.config.NetworkID
	networks := s.bouncerNetworks.Networks()
	s.emit(func(handler Handler) { handler.BouncerNetworksChanged(networkID, networks) })
}

// bindBouncerNetworkLocked sends BOUNCER BIND for a connection that has a
// network to bind to. It needs the capability and a finished SASL login.
// Without either, registering would leave the connection on the bouncer itself,
// so the session fails and this returns false.
func (s *Session) bindBouncerNetworkLocked() bool {
	if s.config.BouncerNetID == "" {
		return true
	}
	if s.bouncerEnabledLocked() && s.saslSucceeded {
		if bind, err := irc.BouncerBind(s.config.BouncerNetID); err == nil {
			s.sendLineLocked([]byte(bind))
			s.bouncerBound = true
			return true
		}
	}
	s.failLocked(ErrorRegistration, BindUnavailableMessage, true)
	return false
}

// failIfUnboundLocked fails a welcome that arrived without the bind, as from a
// server that has no CAP.
func (s *Session) failIfUnboundLocked() bool {
	if s.config.BouncerNetID == "" || s.bouncerBound {
		return false
	}
	s.failLocked(ErrorRegistration, BindUnavailableMessage, true)
	return true
}

// failRefusedBindLocked fails the session when the server refused its bind.
// soju would go on to register the connection unbound. Retrying cannot help: the
// id is wrong or the network is gone.
func (s *Session) failRefusedBindLocked(message irc.Message) bool {
	if !s.bouncerBound || s.sessionState == StateRegistered {
		return false
	}
	if _, ok := irc.ParseBouncerFailure(message); !ok {
		return false
	}
	s.emitMessageReceived(message)
	s.failLocked(ErrorRegistration, serverSentenceOr(message, s.channelTypes,
		"The bouncer refused this network"), false)
	return true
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

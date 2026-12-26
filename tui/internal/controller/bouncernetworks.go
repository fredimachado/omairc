package controller

import (
	"fmt"
	"slices"
	"strings"

	"github.com/fredimachado/omairc/tui/internal/irc"
	"github.com/fredimachado/omairc/tui/internal/session"
)

// The networks behind a bouncer login (soju.im/bouncer-networks). A saved
// profile that is bound to no network is the control connection. Each network it
// lists gets a connection of its own, bound with BOUNCER BIND, and its own
// sidebar section under the profile. Such a network has no profile: it logs in
// with its bouncer's, and the bouncer keeps its channels. The controller keeps
// the list; the connection package starts and stops the sessions. It mirrors
// `client/src/controller/bouncernetworks.rs`.

// bouncerChild is one network of a bouncer login, as the control connection last
// described it.
type bouncerChild struct {
	networkID string
	network   irc.BouncerNetwork
}

// name is what the sidebar shows: the network's own name, else its host, else
// its id.
func (b bouncerChild) name() string {
	for _, name := range []string{b.network.Name, b.network.Host} {
		if name = strings.TrimSpace(name); name != "" {
			return name
		}
	}
	return b.network.NetID
}

// childNetworkID is the network id of netID behind the profile parent. It is
// stable, because the sidebar layout, open queries and transcripts are saved
// under it. A saved profile's id has no dot. The server picks the netid, so
// anything but an ASCII letter, a digit or a dash is written as "_" and two hex
// digits: the id is safe in a settings group and two netids never share one.
func childNetworkID(parent, netID string) string {
	var id strings.Builder
	id.WriteString(parent + ".")
	for index := 0; index < len(netID); index++ {
		character := netID[index]
		if character >= 'A' && character <= 'Z' || character >= 'a' && character <= 'z' ||
			character >= '0' && character <= '9' || character == '-' {
			id.WriteByte(character)
		} else {
			fmt.Fprintf(&id, "_%02x", character)
		}
	}
	return id.String()
}

// isChildIDOf reports whether networkID is one a network behind the profile
// parent would have, known or not.
func isChildIDOf(networkID, parent string) bool {
	return strings.HasPrefix(networkID, parent+".")
}

// bouncerChildOf returns the bouncer network networkID names, with the profile
// it belongs to.
func (c *Controller) bouncerChildOf(networkID string) (parent string, child bouncerChild, ok bool) {
	for parent, children := range c.bouncers {
		for _, child := range children {
			if child.networkID == networkID {
				return parent, child, true
			}
		}
	}
	return "", bouncerChild{}, false
}

func (c *Controller) isBouncerChild(networkID string) bool {
	_, _, ok := c.bouncerChildOf(networkID)
	return ok
}

// BouncerNetwork returns the bouncer network networkID names.
func (c *Controller) BouncerNetwork(networkID string) (irc.BouncerNetwork, bool) {
	_, child, ok := c.bouncerChildOf(networkID)
	return child.network, ok
}

// BouncerNetworkIDs returns the ids of the networks behind the profile parent,
// in the bouncer's order.
func (c *Controller) BouncerNetworkIDs(parent string) []string {
	ids := make([]string, 0, len(c.bouncers[parent]))
	for _, child := range c.bouncers[parent] {
		ids = append(ids, child.networkID)
	}
	return ids
}

// ProfileNetwork is the saved network whose Connect settings networkID uses: the
// bouncer's for a network behind one, else itself.
func (c *Controller) ProfileNetwork(networkID string) string {
	if parent, _, ok := c.bouncerChildOf(networkID); ok {
		return parent
	}
	return networkID
}

// networkBaseName is a registered network's name before any clash suffix: the
// one its bouncer gives it, else the session's. "" for an unknown network.
func (c *Controller) networkBaseName(networkID string) string {
	if _, child, ok := c.bouncerChildOf(networkID); ok {
		return child.name()
	}
	if s := c.manager.Find(networkID); s != nil {
		return s.Name()
	}
	return ""
}

// BouncerNetworkNames returns the name of every network behind a bouncer, so a
// saved network with the same name can be told apart.
func (c *Controller) BouncerNetworkNames() []string {
	var names []string
	for _, children := range c.bouncers {
		for _, child := range children {
			names = append(names, child.name())
		}
	}
	return names
}

// NetworkProblem is the line under a network's name in the sidebar: its last
// error, or why a network behind a bouncer is not up although our connection to
// the bouncer is. It is "" when there is nothing to say.
func (c *Controller) NetworkProblem(networkID string) string {
	if reason := c.LastErrorFor(networkID); reason != "" {
		return reason
	}
	if s := c.manager.Find(networkID); s == nil || s.State() != session.StateRegistered {
		return ""
	}
	return c.bouncerProblem(networkID)
}

// bouncerProblem is the bouncer's error for a network, else "Connecting" or
// "Offline". It is "" when the network is up. An error that may hold a secret is
// not shown.
func (c *Controller) bouncerProblem(networkID string) string {
	_, child, ok := c.bouncerChildOf(networkID)
	if !ok || child.network.State == irc.BouncerNetworkConnected {
		return ""
	}
	features := c.reducer.ServerFeatures(networkID)
	reason := strings.TrimSpace(child.network.Error)
	if reason != "" && irc.AllowsSentence(reason, features.ChannelTypes()) {
		return reason
	}
	switch child.network.State {
	case irc.BouncerNetworkConnecting:
		return "Connecting"
	case irc.BouncerNetworkDisconnected:
		return "Offline"
	}
	return ""
}

// BouncerNetworksChanged hands a control connection's list to the connection
// roster, which owns the login the other connections need. The session runs this
// on its own goroutine, so by now it can have been replaced: only the list the
// registered session still holds counts.
func (c *Controller) BouncerNetworksChanged(networkID string, networks []irc.BouncerNetwork) {
	c.lock()
	defer c.unlock()
	s := c.manager.Find(networkID)
	if s == nil || s.State() != session.StateRegistered ||
		!slices.Equal(s.BouncerNetworks(), networks) {
		return
	}
	if c.OnBouncerNetworksChanged != nil {
		c.OnBouncerNetworksChanged(networkID, networks)
	}
}

// SetBouncerNetworks makes the networks behind parent match the bouncer's list.
// It returns the ids that are new and the ones that are gone, for the caller to
// start and to forget.
func (c *Controller) SetBouncerNetworks(parent string, networks []irc.BouncerNetwork) (added, gone []string) {
	before := c.BouncerNetworkIDs(parent)
	children := make([]bouncerChild, 0, len(networks))
	for _, network := range networks {
		child := bouncerChild{networkID: childNetworkID(parent, network.NetID), network: network}
		children = append(children, child)
		delete(c.goneBouncerNetworks, child.networkID)
		if !slices.Contains(before, child.networkID) {
			added = append(added, child.networkID)
		}
	}
	// A bouncer without networks is still one: networks can be added to it.
	c.bouncers[parent] = children
	for _, id := range before {
		if !c.isBouncerChild(id) {
			gone = append(gone, id)
		}
	}
	c.Publish(irc.ViewNotify{Conversations: true})
	c.notifyStatusChanged()
	return added, gone
}

// DropBouncer drops the whole list behind parent, which stops being a bouncer as
// far as anyone knows. It returns the ids that are gone, for the caller to forget.
func (c *Controller) DropBouncer(parent string) (gone []string) {
	if !c.IsBouncer(parent) {
		return nil
	}
	_, gone = c.SetBouncerNetworks(parent, nil)
	delete(c.bouncers, parent)
	return gone
}

// IsBouncer reports whether the saved profile networkID listed its networks.
func (c *Controller) IsBouncer(networkID string) bool {
	_, ok := c.bouncers[networkID]
	return ok
}

// BouncerNetworkState is where the bouncer's own connection to a network stands,
// in words. It is "" when the bouncer does not say.
func (c *Controller) BouncerNetworkState(networkID string) string {
	if _, child, ok := c.bouncerChildOf(networkID); ok && child.network.State == irc.BouncerNetworkConnected {
		return "Connected"
	}
	return c.bouncerProblem(networkID)
}

// EditBouncer sends a change to the networks behind parent. The answer comes
// through OnBouncerEditFinished. A returned sentence says why nothing was sent.
func (c *Controller) EditBouncer(parent string, edit irc.BouncerEdit) string {
	s := c.manager.Find(parent)
	if s == nil {
		return session.EditUnavailableMessage
	}
	return s.EditBouncer(edit)
}

// BouncerNetworkID is the network id of netID behind the profile parent.
func BouncerNetworkID(parent, netID string) string { return childNetworkID(parent, netID) }

// BouncerEditFinished hands the bouncer's answer to the connection roster.
func (c *Controller) BouncerEditFinished(networkID, netID, reason string) {
	c.lock()
	defer c.unlock()
	if c.OnBouncerEditFinished != nil {
		c.OnBouncerEditFinished(networkID, netID, reason)
	}
	c.notifyStatusChanged()
}

// ForgetBouncerNetwork drops one network its bouncer no longer has: its session
// and everything kept about it. What was on screen goes with it, so the
// bouncer's Status takes the place.
func (c *Controller) ForgetBouncerNetwork(parent, networkID string) {
	focused := c.FocusedNetworkID() == networkID
	c.goneBouncerNetworks[networkID] = true
	c.PersistForgetNetwork(networkID, false)
	c.DiscardSession(networkID)
	c.ForgetNetworkState(networkID)
	if focused {
		c.OpenStatus(parent)
	}
}

// bouncerNetworkGone reports whether an event comes from a network that was just
// dropped. A session's goroutine can still be handing over what it read before
// the drop, and folding that in would bring the network back.
func (c *Controller) bouncerNetworkGone(networkID string) bool {
	return c.goneBouncerNetworks[networkID]
}

// withBouncerNetworks returns order with each bouncer's networks directly under
// it, wherever they were.
func (c *Controller) withBouncerNetworks(order []string) []string {
	if len(c.bouncers) == 0 {
		return order
	}
	placed := make([]string, 0, len(order))
	for _, id := range order {
		if !c.isBouncerChild(id) {
			placed = append(placed, id)
			placed = append(placed, c.BouncerNetworkIDs(id)...)
		}
	}
	return placed
}

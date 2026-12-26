package connection

import (
	"slices"
	"strings"
	"unicode"

	"github.com/fredimachado/omairc/tui/internal/controller"
	"github.com/fredimachado/omairc/tui/internal/irc"
	"github.com/fredimachado/omairc/tui/internal/storage"
)

// The networks behind a saved bouncer, as the Connect sheet lists and edits them.
// They are the bouncer's, not ours: Apply and Remove ask the bouncer, the form is
// locked until it answers, and the list changes when the bouncer says so. Only its
// answer stores or deletes a password. It mirrors
// `client/src/model/connect/bouncer.rs` and `client/src/controller/bounceredit.rs`.

const (
	newNetworkLabel = "New network"
	waitingText     = "Waiting for the bouncer"
)

// bouncerWait is the change that waits for a bouncer's answer.
type bouncerWait struct {
	bouncer  string
	removing bool
	// password is the one the change carries: empty clears it, nil leaves it
	// alone.
	password *string
	// dropped is whether the draft was discarded meanwhile. The answer still
	// settles the password.
	dropped bool
}

// SheetRequest is what a bouncer's news asks of the open sheet.
type SheetRequest struct {
	// Close is set when the bouncer accepted an Apply.
	Close bool
	// Refresh is set when the draft was replaced under the fields.
	Refresh bool
	// FocusSelected is set when the selected network left the list and another
	// took its place.
	FocusSelected bool
}

// TakeSheetRequest returns the request since the last call, and clears it.
func (c *Connection) TakeSheetRequest() SheetRequest {
	request := c.sheetRequest
	c.sheetRequest = SheetRequest{}
	return request
}

// Behind is the bouncer the selected network is behind, or is being added to. It
// is "" for a network of its own.
func (c *Connection) Behind() string {
	if c.addedTo != "" {
		return c.addedTo
	}
	if parent := c.ctrl.ProfileNetwork(c.selectedNetworkID); parent != c.selectedNetworkID {
		return parent
	}
	return ""
}

// isKnown reports whether networkID is a stored network or one behind a bouncer.
func (c *Connection) isKnown(networkID string) bool {
	_, behind := c.ctrl.BouncerNetwork(networkID)
	return behind || c.isStored(networkID)
}

// knownProfile is the network as it is stored, or as its bouncer has it.
func (c *Connection) knownProfile(networkID string) (NetworkProfile, bool) {
	if stored, ok := c.storedProfile(networkID); ok {
		return stored, true
	}
	network, ok := c.ctrl.BouncerNetwork(networkID)
	if !ok {
		return NetworkProfile{}, false
	}
	// The bouncer has defaults for what it does not say.
	return NetworkProfile{
		NetworkID:  networkID,
		Name:       network.Name,
		Host:       network.Host,
		Port:       network.ConnectsToPort(),
		TLSEnabled: network.UsesTLS(),
		Nick:       network.Nickname,
		Username:   network.Username,
		Realname:   network.Realname,
		IconColor:  NoIconColor,
	}, true
}

// IsBouncer reports whether networks can be added to the stored network networkID.
func (c *Connection) IsBouncer(networkID string) bool {
	return c.isStored(networkID) && c.ctrl.IsBouncer(networkID)
}

// bouncerRows is the rows under bouncer: its networks, then one that is being
// added to it.
func (c *Connection) bouncerRows(bouncer string) []NetworkRow {
	var rows []NetworkRow
	for _, id := range c.ctrl.BouncerNetworkIDs(bouncer) {
		shown, _ := c.knownProfile(id)
		selected := id == c.selectedNetworkID
		if selected {
			shown = c.draft
		}
		name := shown.ResolvedName()
		if name == "" {
			network, _ := c.ctrl.BouncerNetwork(id)
			name = network.NetID
		}
		rows = append(rows, NetworkRow{NetworkID: id, DisplayName: name, Stored: true,
			Selected: selected, BehindBouncer: true})
	}
	if c.addedTo != "" && c.addedTo == bouncer {
		name := c.draft.ResolvedName()
		if name == "" {
			name = newNetworkLabel
		}
		rows = append(rows, NetworkRow{NetworkID: c.selectedNetworkID, DisplayName: name,
			Selected: true, BehindBouncer: true})
	}
	return rows
}

// AddToBouncer starts a new network on bouncer. It is refused when Add is, and for
// a network that listed none.
func (c *Connection) AddToBouncer(bouncer string) bool {
	if !c.CanAdd() || !c.IsBouncer(bouncer) {
		return false
	}
	c.addedFrom, c.addedTo = c.selectedNetworkID, bouncer
	c.draft = CreateProfile()
	// No listed network has this id: it ends where a netid would start.
	c.draft.NetworkID = bouncer + "."
	c.selectedNetworkID = c.draft.NetworkID
	c.settleBouncerDraft()
	c.draftChanged()
	c.networksChanged()
	return true
}

// settleBouncerDraft starts a freshly selected draft: nothing failed yet, and
// nothing is typed over the saved password. A change that is still on its way is
// no longer the draft's.
func (c *Connection) settleBouncerDraft() {
	c.bouncerNotice = ""
	if c.bouncerWait != nil {
		c.bouncerWait.dropped = true
	}
	if c.Behind() != "" {
		*c.passwordSecret(c.selectedNetworkID) = draftSecret{
			saved: c.bouncerPasswordSaved(c.selectedNetworkID),
			state: storage.CredentialMissing,
		}
	}
}

// bouncerNetworkProblem is why Apply is refused for a bouncer's network. It needs
// a host. The nick is optional: the bouncer has one of its own.
func (c *Connection) bouncerNetworkProblem() Problem {
	profile := c.draft.Normalized()
	switch {
	case profile.Host == "":
		return ProblemMissingHost
	case profile.Port == 0:
		return ProblemInvalidPort
	case strings.ContainsFunc(profile.Nick+profile.Username, unicode.IsSpace):
		return ProblemUnsendableIdentity
	}
	return ProblemNone
}

// ApplyToBouncer sends what the draft changes to the bouncer and locks the form
// until it answers. It reports whether there was nothing to send.
func (c *Connection) ApplyToBouncer() (unchanged bool) {
	bouncer := c.Behind()
	if bouncer == "" || c.BouncerWaiting() || c.bouncerNetworkProblem() != ProblemNone {
		return false
	}
	draft := c.draft.Normalized()
	wanted := irc.BouncerNetwork{Name: draft.Name, Host: draft.Host, Port: draft.Port,
		TLS: &draft.TLSEnabled, Nickname: draft.Nick, Username: draft.Username, Realname: draft.Realname}
	var password *string
	if secret := c.passwordSecret(c.selectedNetworkID); secret.edited {
		typed := secret.password
		password = &typed
	}
	edit := irc.BouncerEdit{Subcommand: irc.BouncerAdd}
	if network, ok := c.ctrl.BouncerNetwork(c.selectedNetworkID); ok {
		edit.Subcommand, edit.NetID = irc.BouncerChange, network.NetID
		edit.Attributes = irc.BouncerAttributesBetween(&network, wanted, password)
		if edit.Attributes.Empty() {
			return true
		}
	} else {
		edit.Attributes = irc.BouncerAttributesBetween(nil, wanted, password)
	}
	c.sendBouncerEdit(bouncer, edit)
	return false
}

func (c *Connection) removeFromBouncer() {
	if network, ok := c.ctrl.BouncerNetwork(c.selectedNetworkID); ok {
		c.sendBouncerEdit(c.Behind(), irc.BouncerEdit{Subcommand: irc.BouncerDelete, NetID: network.NetID})
	}
}

func (c *Connection) sendBouncerEdit(bouncer string, edit irc.BouncerEdit) {
	wait := &bouncerWait{bouncer: bouncer, removing: edit.Subcommand == irc.BouncerDelete,
		password: edit.Attributes.Password}
	c.bouncerNotice = c.ctrl.EditBouncer(bouncer, edit)
	if c.bouncerNotice == "" {
		c.bouncerWait = wait
	}
	c.draftChanged()
}

// FinishBouncerEdit takes the bouncer's answer: the changed network's netid, or
// why nothing changed.
func (c *Connection) FinishBouncerEdit(bouncer, netID, reason string) {
	wait := c.bouncerWait
	if wait == nil || wait.bouncer != bouncer {
		return
	}
	c.bouncerWait = nil
	if reason == "" && wait.password != nil {
		c.storeBouncerPassword(bouncer, netID, *wait.password)
	}
	switch {
	case wait.dropped:
		return
	case reason != "":
		c.bouncerNotice = reason
		c.draftChanged()
	case wait.removing:
		c.leaveForBouncer(bouncer)
	default:
		c.addedTo = ""
		// The list can still be on its way, and then the bouncer is selected.
		changedID := controller.BouncerNetworkID(bouncer, netID)
		if _, listed := c.ctrl.BouncerNetwork(changedID); !listed {
			changedID = bouncer
		}
		c.selectStored(changedID)
		c.sheetRequest.Close = true
	}
}

// BouncerWaiting reports whether the draft waits for a bouncer's answer.
func (c *Connection) BouncerWaiting() bool {
	return c.bouncerWait != nil && !c.bouncerWait.dropped
}

// BouncerNotice is what became of the last change: it waits, or it failed. It is
// "" for neither.
func (c *Connection) BouncerNotice() string {
	if c.BouncerWaiting() {
		return waitingText
	}
	return c.bouncerNotice
}

// BouncerState is where the bouncer's connection to the selected network stands,
// or "".
func (c *Connection) BouncerState() string {
	state := c.ctrl.BouncerNetworkState(c.selectedNetworkID)
	if state == "" {
		return ""
	}
	return c.BouncerName(c.Behind()) + ": " + state
}

// BouncerName is the name of the stored network bouncer.
func (c *Connection) BouncerName(bouncer string) string {
	profile, _ := c.storedProfile(bouncer)
	return profile.ResolvedName()
}

// heldDraft is a selected bouncer's network from before its bouncer's list
// changed.
type heldDraft struct {
	bouncer string
	clean   bool
}

func (c *Connection) holdBouncerDraft() heldDraft {
	return heldDraft{bouncer: c.Behind(), clean: c.DraftPhase() == DraftClean}
}

// followBouncerDraft settles the selected network after a list change. A draft
// without edits follows its network, one with edits keeps them, and a network that
// is gone leaves its bouncer selected.
func (c *Connection) followBouncerDraft(held heldDraft) {
	if held.bouncer == "" {
		return
	}
	if c.addedTo != "" {
		if !c.IsBouncer(c.addedTo) {
			c.Discard()
			c.sheetRequest.Refresh = true
		}
		return
	}
	known, ok := c.knownProfile(c.selectedNetworkID)
	switch {
	case !ok:
		c.leaveForBouncer(held.bouncer)
	case held.clean && !profilesEqual(known, c.draft):
		c.draft = known
		c.sheetRequest.Refresh = true
		c.draftChanged()
	}
}

// leaveForBouncer selects the bouncer in place of one of its networks.
func (c *Connection) leaveForBouncer(bouncer string) {
	c.selectStored(bouncer)
	c.sheetRequest.FocusSelected = true
}

// setBouncerPassword types into the password of a bouncer's network. Emptying it
// forgets a saved one, on Apply since the bouncer has it too.
func (c *Connection) setBouncerPassword(secret *draftSecret, password string) {
	edited := password != "" || secret.saved
	if secret.password == password && secret.edited == edited {
		return
	}
	secret.password, secret.edited = password, edited
	c.draftChanged()
}

func bouncerPasswordStatus(secret *draftSecret) string {
	switch {
	case secret.password != "":
		return "password changed; apply to save securely"
	case secret.saved && secret.edited:
		return "password is forgotten once applied"
	case secret.saved:
		return "password saved securely"
	}
	return ""
}

// bouncerPasswordKey is where the password of the network networkID behind a
// bouncer is stored. The id alone names it, so a change to the network's host or
// username, here or on the bouncer, does not lose it.
func bouncerPasswordKey(networkID string) storage.CredentialKey {
	return storage.CredentialKey{NetworkID: networkID}
}

// bouncerPasswordSaved reports whether the credential store holds the password of
// a network behind a bouncer. Only one set here is known: the bouncer does not say
// whether it has one.
func (c *Connection) bouncerPasswordSaved(networkID string) bool {
	network, ok := c.ctrl.BouncerNetwork(networkID)
	profile, _ := c.storedProfile(c.ctrl.ProfileNetwork(networkID))
	return ok && slices.Contains(profile.BouncerSecrets, network.NetID)
}

// storeBouncerPassword stores a network's password, or deletes it when it is
// empty. The profile records which networks have one, so removing the bouncer
// deletes them even while it is offline.
func (c *Connection) storeBouncerPassword(bouncer, netID, password string) {
	index := c.storedIndex(bouncer)
	if index < 0 || c.credentials == nil || c.ephemeral {
		return
	}
	key := bouncerPasswordKey(controller.BouncerNetworkID(bouncer, netID))
	before := c.stored[index].BouncerSecrets
	secrets := slices.Clone(before)
	if password == "" {
		result := c.credentials.Remove(key)
		c.noteCredentialResult(result)
		if result.State != storage.CredentialAvailable && result.State != storage.CredentialMissing {
			return
		}
		secrets = slices.DeleteFunc(secrets, func(id string) bool { return id == netID })
	} else {
		result := c.credentials.Write(key, password)
		c.noteCredentialResult(result)
		if result.State != storage.CredentialAvailable {
			return
		}
		if !slices.Contains(secrets, netID) {
			secrets = append(secrets, netID)
		}
	}
	if slices.Equal(before, secrets) {
		return
	}
	c.stored[index].BouncerSecrets = secrets
	if c.draft.NetworkID == bouncer {
		c.draft.BouncerSecrets = slices.Clone(secrets)
	}
	if c.profiles != nil {
		c.recordBackgroundSave(bouncer, c.profiles.Save(storageProfile(c.stored[index])))
	}
}

// keepBouncerPasswords deletes the stored passwords of networks the bouncer no
// longer has.
func (c *Connection) keepBouncerPasswords(bouncer string, networks []irc.BouncerNetwork) {
	profile, _ := c.storedProfile(bouncer)
	for _, netID := range slices.Clone(profile.BouncerSecrets) {
		if !slices.ContainsFunc(networks, func(network irc.BouncerNetwork) bool { return network.NetID == netID }) {
			c.storeBouncerPassword(bouncer, netID, "")
		}
	}
}

// deleteBouncerPasswords deletes the stored password of every network behind
// profile, which is leaving or becoming another login.
func (c *Connection) deleteBouncerPasswords(profile NetworkProfile) {
	if c.credentials == nil || c.ephemeral {
		return
	}
	for _, netID := range profile.BouncerSecrets {
		c.credentials.Remove(bouncerPasswordKey(controller.BouncerNetworkID(profile.NetworkID, netID)))
	}
}

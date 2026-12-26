package irc

import (
	"strconv"
	"strings"
	"unicode"
)

// BouncerNetworksType is the batch type of a full network listing. It takes no
// parameters.
const BouncerNetworksType = "soju.im/bouncer-networks"

// MaxBouncerNetworks is how many networks are kept for one login. A server that
// names more is not believed, so the table cannot grow without bound.
const MaxBouncerNetworks = 256

// BouncerNetworkState is where the bouncer's own connection to a network stands.
type BouncerNetworkState int

const (
	// BouncerNetworkUnknown is a state that was not sent, or a word this client
	// does not know.
	BouncerNetworkUnknown BouncerNetworkState = iota
	BouncerNetworkConnected
	BouncerNetworkConnecting
	BouncerNetworkDisconnected
)

// BouncerNetwork is one upstream network of the login. An attribute the server
// did not send, or sent with no value, is the zero value. It mirrors
// BouncerNetwork in `client/src/irc/bouncer.rs`.
type BouncerNetwork struct {
	// NetID is the server's id for the network. It never changes for the
	// network's lifetime.
	NetID string
	Name  string
	Host  string
	Port  uint16
	// TLS is nil when the server did not say.
	TLS      *bool
	Nickname string
	Username string
	Realname string
	// HasPassword is whether the server says a pass is set. The value itself is
	// dropped on arrival, so nothing that reads this table can show it.
	HasPassword bool
	State       BouncerNetworkState
	// Error is why the network is down. Text from the server, not checked for
	// secrets.
	Error string
}

// UsesTLS reports whether the bouncer connects to the network over TLS. It does
// when it does not say.
func (n BouncerNetwork) UsesTLS() bool { return n.TLS == nil || *n.TLS }

// ConnectsToPort is the port the bouncer connects to. One it does not say follows
// from TLS.
func (n BouncerNetwork) ConnectsToPort() uint16 {
	switch {
	case n.Port != 0:
		return n.Port
	case n.UsesTLS():
		return 6697
	}
	return 6667
}

// set applies one attribute. An empty value clears it, and an unknown name is
// ignored.
func (n *BouncerNetwork) set(name, value string) {
	switch name {
	case "name":
		n.Name = value
	case "host":
		n.Host = value
	case "port":
		port, err := strconv.ParseUint(value, 10, 16)
		if err != nil {
			port = 0
		}
		n.Port = uint16(port)
	case "tls":
		n.TLS = nil
		if value == "1" || value == "0" {
			enabled := value == "1"
			n.TLS = &enabled
		}
	case "nickname":
		n.Nickname = value
	case "username":
		n.Username = value
	case "realname":
		n.Realname = value
	case "pass":
		n.HasPassword = value != ""
	case "state":
		switch value {
		case "connected":
			n.State = BouncerNetworkConnected
		case "connecting":
			n.State = BouncerNetworkConnecting
		case "disconnected":
			n.State = BouncerNetworkDisconnected
		default:
			n.State = BouncerNetworkUnknown
		}
	case "error":
		n.Error = value
	}
}

// BouncerNetworks is the networks of one login, in the order the server first
// named them. The zero value is empty.
type BouncerNetworks struct {
	networks []BouncerNetwork
}

// Networks returns a copy of the table.
func (b *BouncerNetworks) Networks() []BouncerNetwork {
	return append([]BouncerNetwork(nil), b.networks...)
}

// Find returns the network with this id.
func (b *BouncerNetworks) Find(netID string) (BouncerNetwork, bool) {
	if index := b.index(netID); index >= 0 {
		return b.networks[index], true
	}
	return BouncerNetwork{}, false
}

func (b *BouncerNetworks) index(netID string) int {
	for index := range b.networks {
		if b.networks[index].NetID == netID {
			return index
		}
	}
	return -1
}

// Apply reads `BOUNCER NETWORK <netid> <attributes>`, which changes only the
// attributes it names, or `BOUNCER NETWORK <netid> *`, which removes the
// network. Any other line is ignored.
func (b *BouncerNetworks) Apply(message Message) {
	if message.Command != "BOUNCER" || len(message.Params) < 3 ||
		!strings.EqualFold(message.Params[0], "NETWORK") {
		return
	}
	netID := WireText([]byte(message.Params[1]))
	if netID == "" || netID == "*" {
		return
	}
	index := b.index(netID)
	if message.Params[2] == "*" {
		if index >= 0 {
			b.networks = append(b.networks[:index], b.networks[index+1:]...)
		}
		return
	}
	if index < 0 {
		if len(b.networks) >= MaxBouncerNetworks {
			return
		}
		b.networks = append(b.networks, BouncerNetwork{NetID: netID})
		index = len(b.networks) - 1
	}
	for _, attribute := range strings.Split(message.Params[2], ";") {
		name, value, _ := strings.Cut(attribute, "=")
		b.networks[index].set(name, bouncerAttributeText(value))
	}
}

// bouncerAttributeText is an attribute value as display text. The encoding can
// carry a line break, which no attribute has a use for, so control characters
// are dropped.
func bouncerAttributeText(raw string) string {
	return strings.Map(func(mark rune) rune {
		if unicode.IsControl(mark) {
			return -1
		}
		return mark
	}, WireText([]byte(unescapeTagValue(raw))))
}

// BouncerAttributes is what one ADDNETWORK or CHANGENETWORK sends.
type BouncerAttributes struct {
	values [][2]string
	// Password is the network's new server password. Empty clears it, and nil
	// leaves it alone.
	Password *string
}

// BouncerAttributesBetween is what turns the network before into after, or what
// adds after when before is nil. Only what differs is sent, so a nick the bouncer
// filled in by itself is not pinned. Host, port and TLS go together: a port left
// out follows from TLS. An empty value clears an attribute.
func BouncerAttributesBetween(before *BouncerNetwork, after BouncerNetwork, password *string) BouncerAttributes {
	attributes := BouncerAttributes{Password: password}
	old := BouncerNetwork{}
	if before != nil {
		old = *before
	}
	if before == nil || old.Host != after.Host || old.UsesTLS() != after.UsesTLS() ||
		old.ConnectsToPort() != after.ConnectsToPort() {
		tls := "0"
		if after.UsesTLS() {
			tls = "1"
		}
		attributes.values = append(attributes.values, [2]string{"host", after.Host},
			[2]string{"port", strconv.Itoa(int(after.ConnectsToPort()))}, [2]string{"tls", tls})
	}
	for _, attribute := range [][3]string{
		{"name", old.Name, after.Name},
		{"nickname", old.Nickname, after.Nickname},
		{"username", old.Username, after.Username},
		{"realname", old.Realname, after.Realname},
	} {
		if attribute[1] != attribute[2] {
			attributes.values = append(attributes.values, [2]string{attribute[0], attribute[2]})
		}
	}
	return attributes
}

// Empty reports whether there is nothing to send.
func (a BouncerAttributes) Empty() bool { return len(a.values) == 0 && a.Password == nil }

// encoded is the attributes as they go on the wire, in the message-tag encoding.
func (a BouncerAttributes) encoded() string {
	parts := make([]string, 0, len(a.values)+1)
	for _, value := range a.values {
		parts = append(parts, value[0]+"="+escapeTagValue(value[1]))
	}
	if a.Password != nil {
		parts = append(parts, "pass="+escapeTagValue(*a.Password))
	}
	return strings.Join(parts, ";")
}

// The subcommands that change the login's networks.
const (
	BouncerAdd    = "ADDNETWORK"
	BouncerChange = "CHANGENETWORK"
	BouncerDelete = "DELNETWORK"
)

// BouncerEdit is a change to the login's networks. The bouncer answers with the
// same subcommand and the network's id, or with a BouncerFailure.
type BouncerEdit struct {
	// Subcommand is BouncerAdd, BouncerChange or BouncerDelete.
	Subcommand string
	// NetID is the network the change is for. Empty for a new one, whose id the
	// bouncer picks.
	NetID      string
	Attributes BouncerAttributes
}

// IsAnsweredBy reports whether message is the bouncer's answer that the change is
// done.
func (e BouncerEdit) IsAnsweredBy(message Message) bool {
	if message.Command != "BOUNCER" || len(message.Params) < 2 ||
		!strings.EqualFold(message.Params[0], e.Subcommand) {
		return false
	}
	netID := WireText([]byte(message.Params[1]))
	return netID != "" && (e.NetID == "" || netID == e.NetID)
}

// RepeatsPassword reports whether message repeats the password the change
// carries, as typed or as it was sent.
func (e BouncerEdit) RepeatsPassword(message Message) bool {
	if e.Attributes.Password == nil || *e.Attributes.Password == "" {
		return false
	}
	typed := *e.Attributes.Password
	for _, param := range message.Params {
		if strings.Contains(param, typed) || strings.Contains(param, escapeTagValue(typed)) {
			return true
		}
	}
	return false
}

// BouncerFailure is a refused BOUNCER command:
// `FAIL BOUNCER <code> <subcommand> [context...] <description>`. A field the
// server left out is empty.
type BouncerFailure struct {
	// Code is the code as sent, for example INVALID_NETID. The spec's list is
	// still open.
	Code string
	// Subcommand is the refused subcommand, upper-case.
	Subcommand string
	// NetID is the network the command named. Empty for ADDNETWORK, which
	// sends "*".
	NetID     string
	Attribute string
	// Description is text from the server, not checked for secrets.
	Description string
}

// ParseBouncerFailure reads a FAIL BOUNCER line. ok is false for any other line.
// soju leaves out fields the spec asks for: the netid of UNKNOWN_ATTRIBUTE, and
// the subcommand of an INVALID_NETID that refuses a BIND. The code says what the
// last context field is, so those lines are read too.
func ParseBouncerFailure(message Message) (failure BouncerFailure, ok bool) {
	if message.Command != "FAIL" || len(message.Params) < 3 ||
		!strings.EqualFold(message.Params[0], "BOUNCER") {
		return BouncerFailure{}, false
	}
	last := len(message.Params) - 1
	failure.Code = strings.ToUpper(WireText([]byte(message.Params[1])))
	failure.Description = WireText([]byte(message.Params[last]))
	var context []string
	for _, field := range message.Params[2:last] {
		context = append(context, WireText([]byte(field)))
	}
	pop := func() string {
		if len(context) == 0 {
			return ""
		}
		field := context[len(context)-1]
		context = context[:len(context)-1]
		return field
	}

	switch failure.Code {
	case "INVALID_NETID":
		failure.NetID = pop()
	case "INVALID_ATTRIBUTE", "READ_ONLY_ATTRIBUTE", "UNKNOWN_ATTRIBUTE", "NEED_ATTRIBUTE":
		failure.Attribute = pop()
		if len(context) > 1 {
			failure.NetID = pop()
		}
	}
	if failure.NetID == "*" {
		failure.NetID = ""
	}
	if len(context) > 0 {
		failure.Subcommand = strings.ToUpper(context[0])
	}
	return failure, true
}

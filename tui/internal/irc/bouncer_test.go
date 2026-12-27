package irc

import (
	"fmt"
	"strings"
	"testing"
)

// These cases are paired with the tests in `client/src/irc/bouncer.rs` and
// `client/src/irc/secretpolicy.rs`.

func bouncerMessage(t *testing.T, line string) Message {
	t.Helper()
	message, err := Parse(line)
	if err != nil {
		t.Fatalf("parse %q: %v", line, err)
	}
	return message
}

func bouncerTable(t *testing.T, lines ...string) *BouncerNetworks {
	t.Helper()
	networks := &BouncerNetworks{}
	for _, line := range lines {
		networks.Apply(bouncerMessage(t, line))
	}
	return networks
}

func TestBouncerNetworkLineFillsEveryAttribute(t *testing.T) {
	networks := bouncerTable(t, `BOUNCER NETWORK 42 name=My\sAwesome\sNetwork;host=irc.example;port=6697;tls=1;`+
		`nickname=fred;username=f;realname=Fred\sM;pass=hunter2;state=disconnected;`+
		`error=no\sroute\:\sretrying;vendor.example/new=1`)
	got := networks.Networks()
	if len(got) != 1 || got[0].TLS == nil || !*got[0].TLS {
		t.Fatalf("networks = %+v", got)
	}
	if strings.Contains(fmt.Sprintf("%+v", got), "hunter2") {
		t.Fatal("the table must not hold the password")
	}
	got[0].TLS = nil
	want := BouncerNetwork{
		NetID: "42", Name: "My Awesome Network", Host: "irc.example", Port: 6697,
		Nickname: "fred", Username: "f", Realname: "Fred M", HasPassword: true,
		State: BouncerNetworkDisconnected, Error: "no route; retrying",
	}
	if got[0] != want {
		t.Fatalf("network = %+v, want %+v", got[0], want)
	}
}

func TestBouncerPartialUpdateKeepsOtherAttributesAndEmptyValueClears(t *testing.T) {
	networks := bouncerTable(t,
		"BOUNCER NETWORK 42 name=Libera;state=disconnected;error=timeout;pass=x;realname=Fred",
		"bouncer network 42 state=connected;error=;pass;realname")
	got, _ := networks.Find("42")
	want := BouncerNetwork{NetID: "42", Name: "Libera", State: BouncerNetworkConnected}
	if got != want {
		t.Fatalf("network = %+v, want %+v", got, want)
	}
}

func TestBouncerStarRemovesOnlyTheNamedNetworkAndOrderIsKept(t *testing.T) {
	networks := bouncerTable(t,
		"BOUNCER NETWORK 10 name=a", "BOUNCER NETWORK 2 name=b", "BOUNCER NETWORK 7 name=c",
		"BOUNCER NETWORK 2 *", "BOUNCER NETWORK 99 *")
	var ids []string
	for _, network := range networks.Networks() {
		ids = append(ids, network.NetID)
	}
	if strings.Join(ids, " ") != "10 7" {
		t.Fatalf("ids = %v", ids)
	}
}

func TestBouncerUnusableValuesAndLinesAreIgnored(t *testing.T) {
	networks := bouncerTable(t,
		`BOUNCER NETWORK 1 port=99999;tls=yes;state=sideways;name=a\r\nb`,
		"BOUNCER NETWORK 2", "BOUNCER NETWORK * name=x", "BOUNCER ADDNETWORK 3",
		"PRIVMSG NETWORK 4 name=x")
	got := networks.Networks()
	if len(got) != 1 || got[0] != (BouncerNetwork{NetID: "1", Name: "ab"}) {
		t.Fatalf("networks = %+v", got)
	}
}

func TestBouncerTableStopsGrowingAtItsLimit(t *testing.T) {
	networks := &BouncerNetworks{}
	for id := 0; id < MaxBouncerNetworks+5; id++ {
		networks.Apply(bouncerMessage(t, fmt.Sprintf("BOUNCER NETWORK %d name=n", id)))
	}
	networks.Apply(bouncerMessage(t, "BOUNCER NETWORK 0 name=still-updates"))
	got := networks.Networks()
	if len(got) != MaxBouncerNetworks || got[0].Name != "still-updates" {
		t.Fatalf("%d networks, first %+v", len(got), got[0])
	}
}

func TestBouncerEveryFailureCodeIsRead(t *testing.T) {
	// The line, then the subcommand, netid and attribute it names.
	for _, test := range [][4]string{
		{"UNKNOWN_COMMAND FROB :Unknown subcommand", "FROB", "", ""},
		{"ACCOUNT_REQUIRED BIND :Authentication required", "BIND", "", ""},
		{"REGISTRATION_IS_COMPLETED BIND :Too late", "BIND", "", ""},
		{"INVALID_NETID delnetwork 44 :Network not found", "DELNETWORK", "44", ""},
		{"INVALID_ATTRIBUTE ADDNETWORK * port :Bad", "ADDNETWORK", "", "port"},
		{"READ_ONLY_ATTRIBUTE CHANGENETWORK 44 state :Read-only", "CHANGENETWORK", "44", "state"},
		{"UNKNOWN_ATTRIBUTE CHANGENETWORK 44 foo :Unknown", "CHANGENETWORK", "44", "foo"},
		{"NEED_ATTRIBUTE ADDNETWORK host :Missing", "ADDNETWORK", "", "host"},
		// As soju sends them, short of a field.
		{"INVALID_NETID 44 :Unknown network ID", "", "44", ""},
		{"UNKNOWN_ATTRIBUTE CHANGENETWORK foo :Unknown attribute", "CHANGENETWORK", "", "foo"},
		{"UNKNOWN_ERROR ADDNETWORK :Failed to create network", "ADDNETWORK", "", ""},
	} {
		got, ok := ParseBouncerFailure(bouncerMessage(t, "FAIL BOUNCER "+test[0]))
		code, _, _ := strings.Cut(test[0], " ")
		_, description, _ := strings.Cut(test[0], " :")
		want := BouncerFailure{Code: code, Subcommand: test[1], NetID: test[2],
			Attribute: test[3], Description: description}
		if !ok || got != want {
			t.Errorf("%s: got %+v, want %+v", test[0], got, want)
		}
	}
}

func TestAnotherCommandsFailureIsNotABouncerFailure(t *testing.T) {
	for _, line := range []string{
		"FAIL CHATHISTORY INVALID_TARGET LATEST #a :No",
		"FAIL BOUNCER INVALID_NETID",
		"NOTE BOUNCER INVALID_NETID BIND 4 :No",
	} {
		if got, ok := ParseBouncerFailure(bouncerMessage(t, line)); ok {
			t.Errorf("%s: read as %+v", line, got)
		}
	}
}

func TestBouncerAttributesAreMaskedFromTheFirstValue(t *testing.T) {
	// An empty want means the line is not masked.
	for _, test := range [][2]string{
		{"BOUNCER ADDNETWORK host=irc.example;pass=hunter2", "BOUNCER ADDNETWORK ***"},
		{":soju BOUNCER NETWORK 42 name=a;pass=hunter2", "BOUNCER NETWORK 42 ***"},
		{"bouncer CHANGENETWORK pass=hunter two", "BOUNCER CHANGENETWORK ***"},
		{"BOUNCER NETWORK 42 *", ""},
		{"BOUNCER ADDNETWORK 42", ""},
		{"FAIL BOUNCER INVALID_ATTRIBUTE ADDNETWORK * pass :hunter2 is short",
			"FAIL BOUNCER INVALID_ATTRIBUTE ADDNETWORK * pass ***"},
		{"FAIL BOUNCER UNKNOWN_ERROR ADDNETWORK :bad pass=hunter2",
			"FAIL BOUNCER UNKNOWN_ERROR ADDNETWORK ***"},
		{"FAIL BOUNCER INVALID_NETID DELNETWORK 9 :Network not found", ""},
		{"FAIL CHATHISTORY INVALID_TARGET LATEST pass :No", ""},
	} {
		if got, _ := RedactWireLine(test[0], ""); got != test[1] {
			t.Errorf("%s: got %q, want %q", test[0], got, test[1])
		}
	}
	masked, ok := RedactMessage(bouncerMessage(t, "bouncer NETWORK 42 pass=hunter2"), "")
	if !ok || masked.Verb != "BOUNCER" || strings.Join(masked.Parameters, " ") != "NETWORK 42 ***" {
		t.Errorf("message masked as %+v, %v", masked, ok)
	}
}

func TestBouncerPreviewFailsClosedAndPlainSentencesStayReadable(t *testing.T) {
	for _, line := range []string{
		"BOUNCR ADDNETWORK pass=hunter2",
		"B OUNCER ADDNETWORK pass=hunter2",
		"x BOUNCER ADDNETWORK pass=hunter2",
	} {
		if shown, ok := RedactPreviewLine(line, ""); !ok || strings.Contains(shown, "hunter2") {
			t.Errorf("%s: shown as %q, %v", line, shown, ok)
		}
	}
	for _, sentence := range []string{"Bouncer is restarting", "Failed to reach the bouncer"} {
		if shown, ok := RedactPreviewLine(sentence, ""); ok || !AllowsTranscript(sentence, "") {
			t.Errorf("%s: masked as %q", sentence, shown)
		}
	}
}

func liberaNetwork() BouncerNetwork {
	return BouncerNetwork{NetID: "42", Name: "Libera", Host: "irc.libera.chat", Nickname: "fred"}
}

func TestANewNetworkSendsItsAddressAndWhatWasFilledIn(t *testing.T) {
	network := liberaNetwork()
	network.Name, network.Realname, network.Nickname = "My; Net", `Fred \ M`, ""
	password := "hunter 2"
	want := `host=irc.libera.chat;port=6697;tls=1;name=My\:\sNet;realname=Fred\s\\\sM;pass=hunter\s2`
	if got := BouncerAttributesBetween(nil, network, &password).encoded(); got != want {
		t.Fatalf("attributes = %s, want %s", got, want)
	}
}

func TestAChangeSendsOnlyWhatDiffers(t *testing.T) {
	yes, no, empty := true, false, ""
	before := liberaNetwork()
	for want, change := range map[string]struct {
		edit     func(*BouncerNetwork)
		password *string
	}{
		// The defaults the form shows for a port and TLS the bouncer left out are
		// no change.
		"":                                     {edit: func(n *BouncerNetwork) { n.Port, n.TLS = 6697, &yes }},
		`name=Libera\sChat;nickname=`:          {edit: func(n *BouncerNetwork) { n.Name, n.Nickname = "Libera Chat", "" }},
		"host=irc.libera.chat;port=6667;tls=0": {edit: func(n *BouncerNetwork) { n.TLS = &no }},
		"pass=":                                {edit: func(*BouncerNetwork) {}, password: &empty},
	} {
		after := liberaNetwork()
		change.edit(&after)
		attributes := BouncerAttributesBetween(&before, after, change.password)
		if got := attributes.encoded(); got != want || attributes.Empty() != (want == "") {
			t.Errorf("attributes = %q, want %q", got, want)
		}
	}
}

func TestAnEditKnowsItsOwnAnswer(t *testing.T) {
	remove := BouncerEdit{Subcommand: BouncerDelete, NetID: "42"}
	add := BouncerEdit{Subcommand: BouncerAdd}
	for _, test := range []struct {
		edit BouncerEdit
		line string
		want bool
	}{
		{remove, "BOUNCER delnetwork 42", true},
		{remove, "BOUNCER DELNETWORK 43", false},
		{remove, "BOUNCER CHANGENETWORK 42", false},
		{remove, "BOUNCER DELNETWORK", false},
		{remove, "FAIL BOUNCER DELNETWORK 42 :No", false},
		{add, "BOUNCER ADDNETWORK 44", true},
	} {
		if got := test.edit.IsAnsweredBy(bouncerMessage(t, test.line)); got != test.want {
			t.Errorf("IsAnsweredBy(%s) = %v", test.line, got)
		}
	}
}

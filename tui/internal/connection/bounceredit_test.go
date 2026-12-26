package connection

import (
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/fredimachado/omairc/tui/internal/session"
	"github.com/fredimachado/omairc/tui/internal/storage"
)

// Adding, changing and removing a bouncer's networks from the Connect sheet: what
// is asked for, what locks, and what is stored. Paired with
// `client/src/controller/tests/bounceredit.rs` and
// `client/src/model/connect/tests/bouncer.rs`.

// newEditedBouncer is a saved bouncer with a credential store, and Libera
// selected.
func newEditedBouncer(t *testing.T) (*bouncerFixture, *fakeCredentialStore) {
	t.Helper()
	fixture := newSavedBouncer(t)
	store := newFakeCredentialStore()
	fixture.conn.SetCredentialStore(store)
	fixture.conn.Select(sojuLiberaID)
	return fixture, store
}

// answer applies the draft and has the bouncer answer with line.
func (f *bouncerFixture) answer(line string) {
	f.t.Helper()
	if f.conn.ApplyToBouncer() || !f.conn.BouncerWaiting() {
		f.t.Fatalf("nothing was sent: %q", f.conn.BouncerNotice())
	}
	f.inject(sojuID, ":soju "+line+"\r\n")
}

func (f *bouncerFixture) conf() string {
	f.t.Helper()
	text, err := os.ReadFile(filepath.Join(os.Getenv("XDG_CONFIG_HOME"), "omairc", "omairc.conf"))
	if err != nil {
		f.t.Fatal(err)
	}
	return string(text)
}

func (f *bouncerFixture) lastWritten() string {
	written := f.written(sojuID)
	return written[len(written)-1]
}

func (f *bouncerFixture) wantSelected(want string, phase DraftPhase) {
	f.t.Helper()
	if got := f.conn.SelectedNetworkID(); got != want || f.conn.DraftPhase() != phase {
		f.t.Fatalf("selected %q in phase %v, want %q in %v", got, f.conn.DraftPhase(), want, phase)
	}
}

func bouncerSecret(store *fakeCredentialStore) string {
	return store.secrets[storage.CredentialKeyName(storage.CredentialKey{NetworkID: sojuLiberaID})]
}

func TestABouncersNetworksSitUnderItOnTheRail(t *testing.T) {
	fixture, _ := newEditedBouncer(t)
	fixture.conn.Select(sojuID)
	var rows []string
	for _, row := range fixture.conn.Networks() {
		name := row.DisplayName
		if row.BehindBouncer {
			name = "- " + name
		}
		rows = append(rows, name)
	}
	if want := []string{"Soju", "- Libera", "- OFTC", "irc.libera.chat"}; !slices.Equal(rows, want) {
		t.Fatalf("rows = %q, want %q", rows, want)
	}
	if fixture.list(); !fixture.conn.IsBouncer(sojuID) || fixture.conn.IsBouncer("network-2") {
		t.Fatal("a bouncer without networks is still one, and nothing else is")
	}
}

func TestApplyAsksForWhatChangedAndLocksUntilTheAnswer(t *testing.T) {
	fixture, _ := newEditedBouncer(t)
	conn := fixture.conn
	if conn.Behind() != sojuID || conn.Port() != 6697 || conn.BouncerState() != "Soju: Connected" {
		t.Fatalf("behind %q, port %d, state %q", conn.Behind(), conn.Port(), conn.BouncerState())
	}
	if conn.CanDisconnect() || !conn.CanRemove() || !conn.ApplyToBouncer() {
		t.Fatal("a clean network offers Remove, no Disconnect, and has nothing to send")
	}
	conn.SetName("Libera Chat ")
	fixture.answer("FAIL BOUNCER UNKNOWN_ERROR CHANGENETWORK :Name taken")
	if got := fixture.lastWritten(); got != `BOUNCER CHANGENETWORK 42 name=Libera\sChat` {
		t.Fatalf("sent %q", got)
	}
	if conn.BouncerNotice() != "Name taken" || conn.Name() != "Libera Chat " {
		t.Fatalf("notice %q, name %q", conn.BouncerNotice(), conn.Name())
	}

	conn.ApplyToBouncer()
	conn.Select("network-2")
	if conn.SelectedNetworkID() != sojuLiberaID || conn.CanAdd() || conn.CanRemove() ||
		conn.BouncerNotice() != "Waiting for the bouncer" {
		t.Fatalf("not locked: %q", conn.BouncerNotice())
	}
	conn.TakeSheetRequest()
	fixture.inject(sojuID, ":soju BOUNCER NETWORK 42 name=Libera\\sChat\r\n:soju BOUNCER CHANGENETWORK 42\r\n")
	if !conn.TakeSheetRequest().Close || conn.TakeSheetRequest().Close {
		t.Fatal("an accepted Apply closes the sheet, once")
	}
	fixture.wantSelected(sojuLiberaID, DraftClean)
}

func TestANetworkIsAddedToTheBouncerItsRowNames(t *testing.T) {
	fixture, _ := newEditedBouncer(t)
	conn := fixture.conn
	if conn.AddToBouncer("network-2") || !conn.AddToBouncer(sojuID) {
		t.Fatal("networks go on a bouncer")
	}
	rows := conn.Networks()
	if row := rows[3]; row.DisplayName != "New network" || row.Stored || !row.Selected || !row.BehindBouncer {
		t.Fatalf("rows = %+v", rows)
	}
	if conn.Problem() != "Host is required" {
		t.Fatalf("problem = %q", conn.Problem())
	}
	conn.SetHost("irc.ergo.chat")
	conn.SetNick("two words")
	if conn.Problem() == "" {
		t.Fatal("a nick with a space cannot be sent")
	}
	conn.SetNick("")
	fixture.answer("BOUNCER NETWORK 44 name=Ergo;host=irc.ergo.chat\r\n:soju BOUNCER ADDNETWORK 44")
	if !slices.Contains(fixture.written(sojuID), "BOUNCER ADDNETWORK host=irc.ergo.chat;port=6697;tls=1") {
		t.Fatalf("sent %q", fixture.lastWritten())
	}
	fixture.wantSelected("network-1.44", DraftClean)

	conn.AddToBouncer(sojuID)
	conn.Discard()
	fixture.wantSelected("network-1.44", DraftClean)
}

func TestRemovingABouncersNetworkReturnsToTheBouncer(t *testing.T) {
	fixture, _ := newEditedBouncer(t)
	if fixture.conn.RemoveSelected() {
		t.Fatal("nothing is removed before the bouncer answers")
	}
	if got := fixture.lastWritten(); got != "BOUNCER DELNETWORK 42" {
		t.Fatalf("sent %q", got)
	}
	fixture.inject(sojuID, ":soju BOUNCER NETWORK 42 *\r\n:soju BOUNCER DELNETWORK 42\r\n")
	fixture.wantSelected(sojuID, DraftClean)
	if request := fixture.conn.TakeSheetRequest(); request.Close || !request.FocusSelected {
		t.Fatalf("request = %+v", request)
	}
	fixture.wantOrder(sojuID, sojuOFTCID, "network-2")
}

func TestADraftFollowsTheBouncerUntilItIsEdited(t *testing.T) {
	fixture, _ := newEditedBouncer(t)
	conn := fixture.conn
	fixture.inject(sojuID, ":soju BOUNCER NETWORK 42 name=Renamed\r\n")
	if conn.Name() != "Renamed" || !conn.TakeSheetRequest().Refresh {
		t.Fatalf("name = %q", conn.Name())
	}
	conn.SetName("Mine")
	fixture.inject(sojuID, ":soju BOUNCER NETWORK 42 name=Again\r\n")
	if conn.Name() != "Mine" || conn.TakeSheetRequest() != (SheetRequest{}) {
		t.Fatalf("name = %q", conn.Name())
	}
	fixture.inject(sojuID, ":soju BOUNCER NETWORK 42 *\r\n")
	fixture.wantSelected(sojuID, DraftClean)
}

func TestAnOfflineBouncerTakesNoEdit(t *testing.T) {
	fixture, _ := newEditedBouncer(t)
	fixture.ctrl.Session(sojuID).Stop()
	fixture.conn.SetName("Mine")
	fixture.conn.ApplyToBouncer()
	if got := fixture.conn.BouncerNotice(); got != session.EditUnavailableMessage || fixture.conn.BouncerWaiting() {
		t.Fatalf("notice = %q", got)
	}
}

func TestAPasswordIsStoredOnceTheBouncerAcceptsIt(t *testing.T) {
	fixture, store := newEditedBouncer(t)
	conn := fixture.conn
	conn.SetPassword("letmein")
	fixture.answer("FAIL BOUNCER UNKNOWN_ERROR CHANGENETWORK :Try later")
	if bouncerSecret(store) != "" {
		t.Fatal("a refused password was stored")
	}
	fixture.answer("BOUNCER CHANGENETWORK 42")
	if got := bouncerSecret(store); got != "letmein" {
		t.Fatalf("stored %q", got)
	}
	if conf := fixture.conf(); !strings.Contains(conf, "bouncerSecrets=42") || strings.Contains(conf, "letmein") {
		t.Fatalf("conf = %s", conf)
	}
	if !conn.PasswordSet() || conn.CredentialStatus() != "password saved securely" {
		t.Fatalf("status = %q", conn.CredentialStatus())
	}

	conn.SetPassword("")
	if conn.DraftPhase() != DraftDirty || conn.CredentialStatus() != "password is forgotten once applied" {
		t.Fatalf("status = %q", conn.CredentialStatus())
	}
	fixture.answer("BOUNCER CHANGENETWORK 42")
	if got := fixture.lastWritten(); got != "BOUNCER CHANGENETWORK 42 pass=" {
		t.Fatalf("sent %q", got)
	}
	if bouncerSecret(store) != "" || strings.Contains(fixture.conf(), "bouncerSecrets") {
		t.Fatal("the password is still stored")
	}
	// Typing and erasing leaves a password we do not know about alone.
	conn.SetPassword("x")
	conn.SetPassword("")
	if conn.Dirty() {
		t.Fatal("erasing an unsaved password is a change")
	}
}

func TestAPasswordGoesWithItsNetworkItsLoginAndItsBouncer(t *testing.T) {
	for name, leave := range map[string]func(*bouncerFixture){
		"network": func(f *bouncerFixture) { f.list("43 name=OFTC") },
		"login": func(f *bouncerFixture) {
			f.conn.Select(sojuID)
			f.conn.SetAccount("ana")
			f.conn.Apply()
		},
		"bouncer": func(f *bouncerFixture) {
			f.conn.Select(sojuID)
			f.conn.RemoveSelected()
		},
	} {
		t.Run(name, func(t *testing.T) {
			fixture, store := newEditedBouncer(t)
			fixture.conn.SetPassword("letmein")
			fixture.answer("BOUNCER CHANGENETWORK 42")
			// Saving the same login keeps it.
			fixture.conn.Select(sojuID)
			fixture.conn.SetName("Bouncer")
			fixture.conn.Apply()
			if bouncerSecret(store) == "" {
				t.Fatal("renaming the bouncer dropped the password")
			}
			leave(fixture)
			if bouncerSecret(store) != "" || strings.Contains(fixture.conf(), "bouncerSecrets") {
				t.Fatal("the password is still stored")
			}
		})
	}
}

package ui

import (
	"fmt"
	"strconv"
	"strings"

	"charm.land/bubbles/v2/textinput"
	tea "charm.land/bubbletea/v2"
	"charm.land/lipgloss/v2"

	"github.com/fredimachado/omairc/tui/internal/connection"
)

// This file is the Connect sheet: the first-run overlay, the Connection and
// Preferences tabs, and the keyboard focus walk. It mirrors
// `client/src/ui/sheets/connect/` as a file-based component and reads the
// internal/connection model, never internal/irc.

type connectTab int

const (
	connectTabConnection connectTab = iota
	connectTabPreferences
)

// connectField indexes the Connection tab's form stops.
type connectField int

const (
	fieldName connectField = iota
	fieldHost
	fieldPort
	fieldTLS
	fieldNick
	fieldUsername
	fieldRealname
	fieldAutojoin
	fieldConnectOnStartup
	fieldAccount
	fieldBouncerNetwork
	fieldServerPassword
	fieldNickServPassword
	connectFieldCount
)

var connectFieldLabels = [connectFieldCount]string{
	fieldName:             "Name",
	fieldHost:             "Host",
	fieldPort:             "Port",
	fieldTLS:              "TLS",
	fieldNick:             "Nick",
	fieldUsername:         "Username",
	fieldRealname:         "Real name",
	fieldAutojoin:         "Autojoin",
	fieldConnectOnStartup: "Connect automatically",
	fieldAccount:          "Account",
	fieldBouncerNetwork:   "Bouncer network",
	fieldServerPassword:   "Server password",
	fieldNickServPassword: "NickServ password",
}

// prefField indexes the Preferences tab's rows.
type prefField int

const (
	prefReopen prefField = iota
	prefAvatars
	prefUnread
	prefColors
	prefPalette
	prefFieldCount
)

var prefFieldLabels = [prefFieldCount]string{
	prefReopen:  "Reopen direct messages on startup",
	prefAvatars: "Show peer avatars",
	prefUnread:  "Open conversations at unread",
	prefColors:  "Show mIRC colors",
	prefPalette: "Color palette",
}

// connectStopKind names what a focus stop points at.
type connectStopKind int

const (
	stopNetwork connectStopKind = iota
	// stopAddBouncerNetwork adds a network to the bouncer whose row is index.
	stopAddBouncerNetwork
	stopAddNetwork
	stopField
	stopFooter
)

// connectStop is one stop in the sheet's ordered focus walk: a network rail
// row, an Add control, a form field, or a footer button. A field's index is
// its connectField or prefField, and a footer button's is its footerAction, so
// a stop names the same control however many stops come before it. That
// matches the desktop's Stop enum in `client/src/model/connect.rs`.
type connectStop struct {
	kind  connectStopKind
	index int
}

// footerAction indexes the Connection tab's footer buttons.
type footerAction int

const (
	footerRemove footerAction = iota
	footerDiscard
	footerDisconnect
	footerApply
)

var footerLabels = map[footerAction]string{
	footerRemove:     "Remove",
	footerDiscard:    "Discard",
	footerDisconnect: "Disconnect",
	footerApply:      "Apply",
}

// connectSheetState is the sheet's focus, tab, and live text field. The focus
// is the stop itself, not its position: "+ Add network" leaves the walk the
// moment an edit makes the draft dirty, and a position would then name the
// next field, so Name's text would show in Host and commit into it.
type connectSheetState struct {
	tab   connectTab
	focus connectStop
	input textinput.Model
	// armedRemove is the network the next Remove takes out, or "".
	armedRemove string
}

// newConnectSheetState builds the sheet's one live text field through the
// shared newTextInput factory, so the focused field renders with the same
// theme-driven input styles as the composer and the filter overlays. It starts
// on the fixed fallback palette because New builds the sheet before a theme is
// wired; syncSheetField re-applies the live palette whenever focus moves.
func newConnectSheetState() connectSheetState {
	return connectSheetState{input: newTextInput(defaultStyles(), "", "")}
}

// connectVisible reports whether the sheet is on top: first run cannot dismiss
// it, and Ctrl+, reopens it after a profile exists.
func (m *Model) connectVisible() bool {
	if m == nil || m.conn == nil {
		return false
	}
	return m.conn.SetupRequired() || m.connectOpen
}

// openConnect reopens the sheet for the focused network. A walked-to network
// header (Alt+Left / Alt+Right) wins over the controller's focused network, so
// the sheet opens on the row the user is standing on. It mirrors
// `client/src/ui/shell`'s openConnectSheet.
func (m *Model) openConnect() {
	if m.conn == nil {
		return
	}
	networkID := m.sidebarNetworkFocusID
	if networkID == "" {
		networkID = m.ctrl.FocusedNetworkID()
	}
	if networkID != "" {
		m.conn.Select(networkID)
	}
	m.connectOpen = true
	m.sheet.tab = connectTabConnection
	m.focusFirstStop()
	m.sheet.armedRemove = ""
	m.composer.Blur()
	m.syncSheetField()
}

// closeConnect dismisses the sheet and returns focus to the composer.
func (m *Model) closeConnect() {
	m.connectOpen = false
	m.sheet.armedRemove = ""
	m.sheet.input.Blur()
	_ = m.composer.Focus()
}

// connectStops builds the ordered focus walk for the current tab: the network
// rail, the form fields, then the footer buttons.
func (m *Model) connectStops() []connectStop {
	if m.conn == nil {
		return nil
	}
	stops := m.railStops()
	switch m.sheet.tab {
	case connectTabConnection:
		for _, field := range m.connectFields() {
			stops = append(stops, connectStop{kind: stopField, index: int(field)})
		}
		for _, action := range m.footerActions() {
			stops = append(stops, connectStop{kind: stopFooter, index: int(action)})
		}
	case connectTabPreferences:
		for index := 0; index < int(prefFieldCount); index++ {
			stops = append(stops, connectStop{kind: stopField, index: index})
		}
	}
	return stops
}

// railStops is the network rail in the order it is drawn: each row, with an add
// row after each bouncer's networks, then Add network. The add rows leave while
// nothing can be added.
func (m *Model) railStops() []connectStop {
	var stops []connectStop
	canAdd := m.conn.CanAdd()
	bouncer := -1
	closeBouncer := func() {
		if bouncer >= 0 {
			stops = append(stops, connectStop{kind: stopAddBouncerNetwork, index: bouncer})
		}
		bouncer = -1
	}
	for index, row := range m.conn.Networks() {
		if !row.BehindBouncer {
			closeBouncer()
			if canAdd && m.conn.IsBouncer(row.NetworkID) {
				bouncer = index
			}
		}
		stops = append(stops, connectStop{kind: stopNetwork, index: index})
	}
	closeBouncer()
	if canAdd {
		stops = append(stops, connectStop{kind: stopAddNetwork})
	}
	return stops
}

// bouncerNetworkFields is the form of a bouncer's network: the bouncer keeps its
// channels, and our login is the bouncer's own.
var bouncerNetworkFields = []connectField{fieldName, fieldHost, fieldPort, fieldTLS, fieldNick,
	fieldUsername, fieldRealname, fieldServerPassword}

// connectFields is the Connection tab's form for the selected network, in order.
func (m *Model) connectFields() []connectField {
	if m.conn.Behind() != "" {
		return bouncerNetworkFields
	}
	fields := make([]connectField, 0, connectFieldCount)
	for field := connectField(0); field < connectFieldCount; field++ {
		fields = append(fields, field)
	}
	return fields
}

// footerActions returns the footer buttons the draft currently offers.
func (m *Model) footerActions() []footerAction {
	actions := make([]footerAction, 0, 4)
	if m.conn.CanRemove() {
		actions = append(actions, footerRemove)
	}
	actions = append(actions, footerDiscard)
	if m.conn.CanDisconnect() {
		actions = append(actions, footerDisconnect)
	}
	actions = append(actions, footerApply)
	return actions
}

// clampSheetFocus moves the focus onto a stop that is still in the walk after
// the list shrank: a footer button that left falls to Apply, anything else to
// the first stop.
func (m *Model) clampSheetFocus() {
	if stop, ok := m.focusedStop(); ok {
		m.sheet.focus = stop
	}
}

// focusFirstStop puts the focus on the first stop of the current tab.
func (m *Model) focusFirstStop() {
	if stops := m.connectStops(); len(stops) > 0 {
		m.sheet.focus = stops[0]
	}
}

// focusField puts the focus on one Connection field.
func (m *Model) focusField(field connectField) {
	m.sheet.focus = connectStop{kind: stopField, index: int(field)}
}

// focusedStopIndex is the focused stop's position in the walk. A stop that is
// no longer in the walk resolves as clampSheetFocus says.
func (m *Model) focusedStopIndex(stops []connectStop) int {
	for index, stop := range stops {
		if stop == m.sheet.focus {
			return index
		}
	}
	if m.sheet.focus.kind == stopFooter {
		for index, stop := range stops {
			if stop == (connectStop{kind: stopFooter, index: int(footerApply)}) {
				return index
			}
		}
	}
	return 0
}

func (m *Model) focusedStop() (connectStop, bool) {
	stops := m.connectStops()
	if len(stops) == 0 {
		return connectStop{}, false
	}
	return stops[m.focusedStopIndex(stops)], true
}

func (m *Model) stopFocused(stop connectStop) bool {
	focused, ok := m.focusedStop()
	return ok && focused == stop
}

// stepSheet commits the live field, moves the focus by delta (wrapping), and
// loads the next field. The walk is read after the commit, which can add or
// drop stops, so the step starts from where the focused stop now sits.
func (m *Model) stepSheet(delta int) {
	// A secret's field opens empty, so committing it here would clear a saved one.
	// Typing has committed it already.
	if stop, ok := m.focusedStop(); ok {
		if _, isSecret := m.stopIsText(stop); !isSecret {
			m.commitSheetField()
		}
	}
	stops := m.connectStops()
	if len(stops) == 0 {
		return
	}
	index := m.focusedStopIndex(stops) + delta
	index = ((index % len(stops)) + len(stops)) % len(stops)
	m.sheet.focus = stops[index]
	m.syncSheetField()
}

// stepSheetNetwork walks the network rail from anywhere in the sheet
// (Alt+Left / Alt+Right) and puts focus on the newly selected row.
func (m *Model) stepSheetNetwork(delta int) {
	rows := m.conn.Networks()
	if len(rows) == 0 {
		return
	}
	current := 0
	for index, row := range rows {
		if row.Selected {
			current = index
			break
		}
	}
	if delta != 0 {
		current = ((current+delta)%len(rows) + len(rows)) % len(rows)
	}
	m.conn.Select(rows[current].NetworkID)
	m.sheet.focus = connectStop{kind: stopNetwork, index: current}
	m.syncSheetField()
}

// toggleConnectTab switches between Connection and Preferences.
func (m *Model) toggleConnectTab() {
	if m.sheet.tab == connectTabConnection {
		m.sheet.tab = connectTabPreferences
	} else {
		m.sheet.tab = connectTabConnection
	}
	m.focusFirstStop()
	m.syncSheetField()
}

// activateConnectStop is Enter: rail rows select, Add network adds, footer
// buttons activate, and fields walk to the next stop.
func (m *Model) activateConnectStop() {
	stop, ok := m.focusedStop()
	if !ok {
		return
	}
	switch stop.kind {
	case stopNetwork:
		rows := m.conn.Networks()
		if stop.index >= 0 && stop.index < len(rows) {
			m.conn.Select(rows[stop.index].NetworkID)
		}
		m.stepSheet(1)
	case stopAddBouncerNetwork:
		rows := m.conn.Networks()
		if stop.index < len(rows) && m.conn.AddToBouncer(rows[stop.index].NetworkID) {
			m.sheet.tab = connectTabConnection
			m.focusField(fieldName)
		}
		m.syncSheetField()
	case stopAddNetwork:
		m.addConnectNetwork()
	case stopField:
		m.stepSheet(1)
	case stopFooter:
		m.activateFooter(footerAction(stop.index))
	}
}

// addConnectNetwork is Ctrl+N and Enter on "+ Add network": a new draft with
// the focus on Name, as the desktop's add() requests Stop::Field(Name).
func (m *Model) addConnectNetwork() {
	if m.conn.Add() {
		m.sheet.tab = connectTabConnection
		m.focusField(fieldName)
	}
	m.syncSheetField()
}

// activateFooter runs one footer button.
func (m *Model) activateFooter(action footerAction) {
	if action != footerRemove {
		m.sheet.armedRemove = ""
	}
	switch action {
	case footerRemove:
		if m.conn.Behind() != "" {
			// This removes it for every client of the bouncer, so it asks first.
			m.armRemoveSelected()
			return
		}
		m.conn.RemoveSelected()
	case footerDiscard:
		m.conn.Discard()
	case footerDisconnect:
		m.conn.DisconnectSelected()
	case footerApply:
		m.applyConnect()
		return
	}
	m.clampSheetFocus()
	m.syncSheetField()
}

// isConnectApplyKey reports whether a key press is the window-level Apply
// chord. `client/src/ui/shell` binds Ctrl+Return and Ctrl+Enter separately; the
// keystroke string can read ctrl+enter or ctrl+return, and the raw message
// must be checked when a terminal strips the ctrl+ prefix from Enter.
// Windows Terminal and ConPTY have no distinct VT encoding for Ctrl+Enter:
// they send LF (0x0a), which ultraviolet decodes as ctrl+j
// (microsoft/terminal#6912). Treat that alias while the Connect sheet is
// open so Apply works from any field on Windows.
func isConnectApplyKey(key string, msg tea.KeyPressMsg) bool {
	if msg.Mod&tea.ModShift != 0 {
		return false
	}
	switch key {
	case "ctrl+enter", "ctrl+return", "ctrl+j", "ctrl+m":
		return true
	}
	if msg.Mod&tea.ModCtrl == 0 {
		return false
	}
	switch msg.Code {
	case tea.KeyEnter, tea.KeyKpEnter, 'j', 'J', 'm', 'M':
		return true
	}
	return false
}

// applyConnect is Ctrl+Enter: apply the selected network from any tab. It
// dismisses the sheet only when a session was accepted, mirrors the stored
// roster into the sidebar order, and opens that network's Status transcript. For a
// bouncer's network it asks the bouncer, and settleSheet dismisses the sheet once
// the bouncer accepts.
func (m *Model) applyConnect() {
	if m.conn.Behind() != "" {
		if m.conn.ApplyToBouncer() {
			m.closeConnect()
		}
		return
	}
	if !m.conn.Apply() {
		return
	}
	networkID := m.conn.SelectedNetworkID()
	m.syncSidebarNetworkOrder()
	m.alignConnectionStoredOrder()
	m.closeConnect()
	m.switchSelection(func() {
		m.ctrl.OpenStatus(networkID)
	})
}

// settleSheet catches the open sheet up with what a bouncer said: it closes after
// an accepted Apply, and a network that left the rail hands its focus on.
func (m *Model) settleSheet() {
	if m.conn == nil {
		return
	}
	request := m.conn.TakeSheetRequest()
	if request == (connection.SheetRequest{}) || !m.connectVisible() {
		return
	}
	if request.Close {
		networkID := m.conn.SelectedNetworkID()
		m.closeConnect()
		m.switchSelection(func() {
			m.ctrl.OpenStatus(networkID)
		})
		return
	}
	if request.FocusSelected {
		m.focusSelectedNetwork()
	}
	m.clampSheetFocus()
	m.syncSheetField()
}

// focusSelectedNetwork puts the focus on the selected network's rail row.
func (m *Model) focusSelectedNetwork() {
	for index, row := range m.conn.Networks() {
		if row.Selected {
			m.sheet.focus = connectStop{kind: stopNetwork, index: index}
		}
	}
}

// armRemoveSelected is Ctrl+Shift+Delete: the first press arms, the second
// removes, matching the sheet's two-step remove.
func (m *Model) armRemoveSelected() {
	if !m.conn.CanRemove() {
		return
	}
	if id := m.conn.SelectedNetworkID(); m.sheet.armedRemove != id {
		m.sheet.armedRemove = id
		return
	}
	m.sheet.armedRemove = ""
	m.conn.RemoveSelected()
	m.clampSheetFocus()
	m.syncSheetField()
}

// stopIsText reports whether a field takes typed text, and whether it is a
// secret that renders masked.
func (m *Model) stopIsText(stop connectStop) (isText, isSecret bool) {
	if stop.kind != stopField || m.sheet.tab != connectTabConnection {
		return false, false
	}
	switch connectField(stop.index) {
	case fieldName, fieldHost, fieldPort, fieldNick, fieldUsername, fieldRealname, fieldAutojoin,
		fieldAccount, fieldBouncerNetwork:
		return true, false
	case fieldServerPassword, fieldNickServPassword:
		return true, true
	}
	return false, false
}

// stopIsToggle reports whether a field flips on Space.
func (m *Model) stopIsToggle(stop connectStop) bool {
	if stop.kind != stopField {
		return false
	}
	if m.sheet.tab == connectTabPreferences {
		return true
	}
	switch connectField(stop.index) {
	case fieldTLS, fieldConnectOnStartup:
		return true
	}
	return false
}

// stopText is the committed value a text field shows when it is not focused.
// A secret is never read back, so it returns "".
func (m *Model) stopText(stop connectStop) string {
	switch connectField(stop.index) {
	case fieldName:
		return m.conn.Name()
	case fieldHost:
		return m.conn.Host()
	case fieldPort:
		return strconv.Itoa(m.conn.Port())
	case fieldNick:
		return m.conn.Nick()
	case fieldUsername:
		return m.conn.Username()
	case fieldRealname:
		return m.conn.Realname()
	case fieldAutojoin:
		return m.conn.Autojoin()
	case fieldAccount:
		return m.conn.Account()
	case fieldBouncerNetwork:
		return m.conn.BouncerNetwork()
	}
	return ""
}

// syncSheetField loads the focused text field into the live input (or blurs it
// for toggles and buttons).
func (m *Model) syncSheetField() {
	stop, ok := m.focusedStop()
	if !ok {
		m.sheet.input.Blur()
		return
	}
	isText, isSecret := m.stopIsText(stop)
	if !isText {
		m.sheet.input.Blur()
		return
	}
	// The field keeps the live palette across a theme change without rebuilding
	// the sheet state, because applyStyles cannot reach into the sheet.
	m.sheet.input.SetStyles(m.styles.Input)
	m.sheet.input.SetWidth(m.overlayInputWidth())
	m.sheet.input.Placeholder = ""
	m.sheet.input.EchoMode = textinput.EchoNormal
	if isSecret {
		m.sheet.input.EchoMode = textinput.EchoPassword
	}
	m.sheet.input.SetValue(m.stopText(stop))
	_ = m.sheet.input.Focus()
	m.sheet.input.CursorEnd()
}

// commitSheetField writes the live input back into the draft.
func (m *Model) commitSheetField() {
	stop, ok := m.focusedStop()
	if !ok {
		return
	}
	isText, _ := m.stopIsText(stop)
	if !isText {
		return
	}
	value := m.sheet.input.Value()
	switch connectField(stop.index) {
	case fieldName:
		m.conn.SetName(value)
	case fieldHost:
		m.conn.SetHost(value)
	case fieldPort:
		port, err := strconv.Atoi(strings.TrimSpace(value))
		if err != nil {
			port = 0
		}
		m.conn.SetPort(port)
	case fieldNick:
		m.conn.SetNick(value)
	case fieldUsername:
		m.conn.SetUsername(value)
	case fieldRealname:
		m.conn.SetRealname(value)
	case fieldAutojoin:
		m.conn.SetAutojoin(value)
	case fieldAccount:
		m.conn.SetAccount(value)
	case fieldBouncerNetwork:
		m.conn.SetBouncerNetwork(value)
	case fieldServerPassword:
		m.conn.SetPassword(value)
	case fieldNickServPassword:
		m.conn.SetNickServPassword(value)
	}
}

// flipFocusedToggle flips the focused toggle. It reports whether it consumed
// the key.
func (m *Model) flipFocusedToggle() bool {
	stop, ok := m.focusedStop()
	if !ok || !m.stopIsToggle(stop) {
		return false
	}
	if m.sheet.tab == connectTabConnection && m.conn.BouncerWaiting() {
		return true
	}
	if m.sheet.tab == connectTabPreferences {
		switch prefField(stop.index) {
		case prefReopen:
			m.conn.SetReopenDirects(!m.conn.ReopenDirects())
		case prefAvatars:
			m.conn.SetShowAvatars(!m.conn.ShowAvatars())
		case prefUnread:
			m.conn.SetOpenAtUnread(!m.conn.OpenAtUnread())
		case prefColors:
			m.conn.SetShowIrcColors(!m.conn.ShowIrcColors())
		case prefPalette:
			m.conn.CycleColorPalette()
		}
		return true
	}
	switch connectField(stop.index) {
	case fieldTLS:
		m.conn.SetTLSEnabled(!m.conn.TLSEnabled())
	case fieldConnectOnStartup:
		m.conn.SetConnectOnStartup(!m.conn.ConnectOnStartup())
	}
	return true
}

// updateSheetInput hands a key, a paste or a cursor blink to the focused text field
// and commits what it changed. The form is locked while a bouncer works on the
// draft.
func (m *Model) updateSheetInput(msg tea.Msg) tea.Cmd {
	if m.sheet.tab == connectTabConnection && m.conn.BouncerWaiting() {
		return nil
	}
	before := m.sheet.input.Value()
	var cmd tea.Cmd
	m.sheet.input, cmd = m.sheet.input.Update(msg)
	if m.sheet.input.Value() != before {
		m.commitSheetField()
	}
	return cmd
}

// handleConnectKey folds one key while the sheet is on top. The sheet is modal:
// no other chord reaches the columns behind it.
func (m *Model) handleConnectKey(key string, msg tea.KeyPressMsg) (tea.Model, tea.Cmd) {
	if key != "ctrl+shift+delete" && key != "enter" {
		m.sheet.armedRemove = ""
	}
	switch key {
	case "esc", "escape":
		// First run cannot be dismissed; a stored profile lets Escape close.
		if !m.conn.SetupRequired() {
			m.closeConnect()
		}
		return m, nil
	case "tab":
		m.stepSheet(1)
		return m, nil
	case "shift+tab":
		m.stepSheet(-1)
		return m, nil
	case "enter":
		m.activateConnectStop()
		return m, nil
	case "ctrl+tab":
		m.toggleConnectTab()
		return m, nil
	case "alt+left":
		m.stepSheetNetwork(-1)
		return m, nil
	case "alt+right":
		m.stepSheetNetwork(1)
		return m, nil
	case "ctrl+n":
		m.addConnectNetwork()
		return m, nil
	case "ctrl+shift+delete":
		m.armRemoveSelected()
		return m, nil
	case "space":
		if m.flipFocusedToggle() {
			return m, nil
		}
	}
	stop, ok := m.focusedStop()
	if ok {
		isText, _ := m.stopIsText(stop)
		if isText {
			return m, m.updateSheetInput(msg)
		}
	}
	return m, nil
}

// connectCard renders the Connect sheet as one card block through the shared
// overlay frame in model.go.
func (m *Model) connectCard(width int) string {
	return m.overlayCardBlock(width, m.connectCardBody)
}

// connectCardContent is the sheet's rows plus the metadata the viewport needs:
// how many leading rows are the pinned header, how many trailing rows are the
// pinned footer, and the row the focused stop landed on (-1 when none did).
type connectCardContent struct {
	lines      []string
	headerRows int
	footerRows int
	focusRow   int
}

// connectCardBody is the sheet's content, before the shared frame. It windows
// the rows through windowCardRows so a short terminal scrolls the fields between
// the pinned title/tabs and the pinned validation/action rows, keeping the
// focused control reachable instead of clipping the action row off the bottom.
func (m *Model) connectCardBody(inner int) []string {
	content := m.connectCardContent(inner)
	return windowCardRows(content.lines, content.headerRows, content.footerRows,
		content.focusRow, m.overlayCardRowBudget())
}

// connectCardContent builds the sheet's rows and records where the focused stop
// renders, so connectCardBody can scroll it into view. inner is the content
// width inside the border; every human-readable line is ellipsized to inner
// cells, because the shared frame in model.go owns the border and the outer
// width.
func (m *Model) connectCardContent(inner int) connectCardContent {
	content := connectCardContent{focusRow: -1}
	add := func(line string) {
		content.lines = append(content.lines, ellipsizeLine(line, inner))
	}
	markFocus := func(stop connectStop) {
		if m.stopFocused(stop) {
			content.focusRow = len(content.lines)
		}
	}

	add(m.connectTitleLine())
	add(m.connectTabLine())
	content.headerRows = len(content.lines)

	add(m.sectionHeader("NETWORKS", inner))
	rows := m.conn.Networks()
	for _, stop := range m.railStops() {
		markFocus(stop)
		add(m.railLine(stop, rows))
	}
	add("")

	if m.sheet.tab == connectTabConnection {
		for _, field := range m.connectFields() {
			markFocus(connectStop{kind: stopField, index: int(field)})
			add(m.connectFieldLine(field, inner))
		}
	} else {
		for index, line := range m.preferencesLines() {
			markFocus(connectStop{kind: stopField, index: index})
			add(line)
		}
	}

	// The persistence and credential sentences render beside the validation
	// problem, muted, on both tabs, with where a bouncer's network stands and what
	// became of the last change to it. An empty value renders nothing.
	for _, status := range []string{m.conn.BouncerState(), m.conn.PersistenceStatus(),
		m.conn.CredentialStatus()} {
		if status != "" {
			add(m.styles.MutedLine.Render(status))
		}
	}
	if notice := m.conn.BouncerNotice(); notice != "" {
		style := m.styles.StatusErr
		if m.conn.BouncerWaiting() {
			style = m.styles.MutedLine
		}
		add(style.Render(notice))
	}

	// The validation problem is the first pinned footer row, so a scrolled
	// sheet never hides why Apply is unavailable. It is present on both tabs.
	if problem := m.conn.Problem(); problem != "" {
		add(m.styles.StatusErr.Render("✗ " + problem))
	} else {
		add("")
	}
	content.footerRows = 1

	if m.sheet.tab == connectTabConnection {
		if m.footerFocused() {
			content.focusRow = len(content.lines)
		}
		add(m.connectFooterLine())
		content.footerRows = 2
	}
	return content
}

// railLine renders one stop of the network rail. A bouncer's networks and the row
// that adds one are indented under it.
func (m *Model) railLine(stop connectStop, rows []connection.NetworkRow) string {
	focused := m.stopFocused(stop)
	style := m.styles.SheetField
	if stop.kind == stopNetwork {
		style = m.styles.SheetRow
	}
	if focused {
		style = m.styles.SheetRowFocused.Background(m.styles.Colors.SurfaceRaised)
	}
	switch stop.kind {
	case stopAddBouncerNetwork:
		return style.Render("    + Add to " + rows[stop.index].DisplayName)
	case stopAddNetwork:
		return style.Render("  + Add network")
	}
	row := rows[stop.index]
	marker := "  "
	markerStyle := m.styles.SheetField
	if row.Selected {
		marker = "▸ "
		markerStyle = m.styles.SheetRowFocused
	}
	if row.BehindBouncer {
		marker = "  " + marker
	}
	line := markerStyle.Render(marker) + style.Render(row.DisplayName)
	if !row.Stored {
		line += " " + m.styles.BadgeMuted.Render("new")
	}
	return line
}

// footerFocused reports whether any footer action holds the sheet focus, so the
// viewport can treat the action row as the focused one.
func (m *Model) footerFocused() bool {
	for _, action := range m.footerActions() {
		if m.stopFocused(connectStop{kind: stopFooter, index: int(action)}) {
			return true
		}
	}
	return false
}

// connectTitleLine is the "Connect" heading.
func (m *Model) connectTitleLine() string {
	return m.styles.SheetTitle.Render("Connect")
}

// connectTabLine renders the two sheet tabs as one segmented rail: the active
// tab is accented and underlined, the inactive one stays dim, and both sit on
// the raised surface so the pair reads as a tab strip.
func (m *Model) connectTabLine() string {
	return m.connectTab("Connection", m.sheet.tab == connectTabConnection) + " " +
		m.connectTab("Preferences", m.sheet.tab == connectTabPreferences)
}

// connectTab renders one tab label.
func (m *Model) connectTab(label string, active bool) string {
	style := m.styles.SheetTab
	if active {
		style = m.styles.SheetTabActive
	}
	return style.Background(m.styles.Colors.SurfaceRaised).Render(" " + label + " ")
}

// connectChip renders a toggle as an on/off pill on the raised surface, so the
// state reads as a switch instead of a bracketed checkbox.
func (m *Model) connectChip(on bool) string {
	style := m.styles.SheetButtonMuted
	label := "off"
	if on {
		style = m.styles.SheetToggleOn
		label = "on"
	}
	return style.Background(m.styles.Colors.SurfaceRaised).Render(" " + label + " ")
}

// connectTokenChip renders a choice value (classic/vivid) as a raised pill.
func (m *Model) connectTokenChip(token string) string {
	return m.styles.SheetToggleOn.Background(m.styles.Colors.SurfaceRaised).Render(" " + token + " ")
}

// connectFieldLine renders one Connection-tab field: a label column, then
// either a toggle chip or the bracketed value box.
func (m *Model) connectFieldLine(field connectField, inner int) string {
	stop := connectStop{kind: stopField, index: int(field)}
	focused := m.stopFocused(stop)
	labelStyle := m.styles.SheetField
	if focused {
		labelStyle = m.styles.SheetFieldActive.Foreground(m.styles.Colors.Accent)
	}
	label := labelStyle.Render(fmt.Sprintf("%-21s", connectFieldLabels[field]))
	var value string
	switch field {
	case fieldTLS:
		value = m.connectChip(m.conn.TLSEnabled())
	case fieldConnectOnStartup:
		value = m.connectChip(m.conn.ConnectOnStartup())
	default:
		boxStyle := m.styles.SheetField
		if focused {
			boxStyle = m.styles.SheetFieldActive.Foreground(m.styles.Colors.Accent)
		}
		value = boxStyle.Render("[" + m.fieldDisplayValue(stop) + "]")
	}
	line := label + " " + value
	if inner > 0 && lipgloss.Width(line) > inner {
		budget := inner - lipgloss.Width(label) - 1
		if budget < 1 {
			return ellipsizeLine(line, inner)
		}
		line = label + " " + ellipsizeLine(value, budget)
	}
	return line
}

// preferencesLines renders the Preferences-tab rows.
func (m *Model) preferencesLines() []string {
	lines := make([]string, 0, prefFieldCount)
	for index := 0; index < int(prefFieldCount); index++ {
		stop := connectStop{kind: stopField, index: index}
		style := m.styles.SheetField
		if m.stopFocused(stop) {
			style = m.styles.SheetFieldActive.Foreground(m.styles.Colors.Accent)
		}
		field := prefField(index)
		var chip string
		switch field {
		case prefReopen:
			chip = m.connectChip(m.conn.ReopenDirects())
		case prefAvatars:
			chip = m.connectChip(m.conn.ShowAvatars())
		case prefUnread:
			chip = m.connectChip(m.conn.OpenAtUnread())
		case prefColors:
			chip = m.connectChip(m.conn.ShowIrcColors())
		case prefPalette:
			chip = m.connectTokenChip(m.conn.ColorPaletteToken())
		}
		lines = append(lines, chip+" "+style.Render(prefFieldLabels[field]))
	}
	return lines
}

// fieldDisplayValue is the live value for a text field: the input while it is
// focused, else the committed draft. A secret renders as a mask.
func (m *Model) fieldDisplayValue(stop connectStop) string {
	_, isSecret := m.stopIsText(stop)
	focused := m.stopFocused(stop)
	if isSecret {
		set := m.secretSet(connectField(stop.index))
		if focused {
			set = m.sheet.input.Value() != ""
		}
		if set {
			return "••••••"
		}
		return ""
	}
	if focused {
		return m.sheet.input.Value()
	}
	return m.stopText(stop)
}

func (m *Model) secretSet(field connectField) bool {
	switch field {
	case fieldServerPassword:
		return m.conn.PasswordSet()
	case fieldNickServPassword:
		return m.conn.NickServSet()
	}
	return false
}

// connectFooterLine renders the footer buttons as raised-surface pills. Apply
// is muted while the draft has a problem, and the focused button is accented
// (or underlined while muted) so the keyboard walk stays visible.
func (m *Model) connectFooterLine() string {
	actions := m.footerActions()
	parts := make([]string, 0, len(actions))
	for _, action := range actions {
		label := footerLabels[action]
		if action == footerRemove && m.sheet.armedRemove == m.conn.SelectedNetworkID() {
			label = "Remove " + m.conn.DisplayName() + "?"
		}
		style := m.styles.SheetButton
		muted := action == footerApply && (m.conn.Problem() != "" || m.conn.BouncerWaiting())
		if muted {
			style = m.styles.SheetButtonMuted
		}
		if m.stopFocused(connectStop{kind: stopFooter, index: int(action)}) {
			if muted {
				style = m.styles.SheetButtonMuted.Underline(true)
			} else {
				style = m.styles.SheetButtonFocus
			}
		}
		parts = append(parts, style.Background(m.styles.Colors.SurfaceRaised).Render(" "+label+" "))
	}
	return strings.Join(parts, " ")
}

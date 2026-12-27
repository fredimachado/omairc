package controller

import (
	"time"

	"github.com/fredimachado/omairc/tui/internal/irc"
)

// ConversationSnapshot is one sidebar row. The fields mirror the roles
// ConversationListModel exposes (`client/src/controller/snapshots.rs`): conversation
// unread, mention, direct, networkId, conversationId, conversationName, typing
// muted, presence, avatar, bot.
type ConversationSnapshot struct {
	Conversation     string
	Unread           int
	Mention          bool
	Direct           bool
	NetworkID        string
	ConversationID   string
	ConversationName string
	Typing           bool
	Muted            bool
	Presence         string
	Avatar           string
	Bot              bool
}

// MessageSnapshot is one transcript row of the selected conversation. The
// fields mirror the roles MessageListModel exposes (`client/src/controller/snapshots.rs`)
// minus the visual-only rows, which are a view concern.
type MessageSnapshot struct {
	Author           string
	Time             time.Time
	Body             string
	Kind             string
	Origin           string
	MsgID            string
	Sequence         int64
	Mentioned        bool
	OnlyVisibleToYou bool
	// ReplyTo is the +draft/reply parent msgid, empty when the line is not a
	// reply. ReplyPreview is the line drawn above it ("↪ author: text", or
	// "↪ reply" when the parent is not loaded), empty when ReplyTo is.
	ReplyTo      string
	ReplyPreview string
	// Reactions are the chips under a chat line, in first-seen order.
	Reactions []ReactionSnapshot
}

// ReactionSnapshot is one reaction chip: the emoji, how many nicks sent it and
// who they are. It mirrors ReactionChip in client/src/irc/reaction.rs.
type ReactionSnapshot struct {
	Emoji string
	Count int
	Nicks []string
}

// MemberSnapshot is one member-panel row of the selected channel. The fields
// mirror the roles MemberListModel exposes (`client/src/controller/snapshots.rs`)
// including BotRole.
type MemberSnapshot struct {
	Nick    string
	Label   string
	Status  string
	Away    bool
	Account string
	Bot     bool
	// Realname is the meaningful gecos. Userhost is "user@host" when known.
	// Labels are the query-header facts.
	Realname string
	Userhost string
	Labels   []string
}

// PeerHeader is the direct-message header: presence, meaningful real name
// and the short account, operator, and bot labels. Nick is the display nick.
type PeerHeader struct {
	Nick     string
	Presence string
	Realname string
	Labels   []string
}

// InboxSnapshot is one session-inbox row for the shell. It mirrors the
// IrcInboxModel roles (kind, networkId, actor, target, preview, msgid, label).
type InboxSnapshot struct {
	Kind      string
	NetworkID string
	Actor     string
	Target    string
	Preview   string
	MsgID     string
	Label     string
}

// Conversations returns the sidebar rows in sidebar order: channels, then
// direct messages, grouped by the controller's network order. A channel you
// have left stays among the channels. The slice is the cached snapshot Publish
// last rebuilt; callers must not mutate it.
func (c *Controller) Conversations() []ConversationSnapshot {
	return c.conversations
}

// Messages returns the selected conversation's transcript rows, oldest first.
// The slice is the cached snapshot Publish last rebuilt; callers must not
// mutate it.
func (c *Controller) Messages() []MessageSnapshot {
	return c.messages
}

// UnreadMarkRow reports the transcript row the "New messages" boundary sits
// above: the index into Messages of the message whose sequence equals the
// conversation's unread mark. It returns -1 when there is no mark, or when the
// mark is on the first row and that row has no date rule above it. A leading
// date gives the boundary something to separate from, matching
// MessageListModel::buildView's !view.empty guard.
func (c *Controller) UnreadMarkRow() int {
	if c.selected == nil {
		return -1
	}
	conversation := c.reducer.Find(*c.selected)
	if conversation == nil || conversation.UnreadMark == nil {
		return -1
	}
	for index, message := range conversation.Messages {
		if message.Sequence != *conversation.UnreadMark {
			continue
		}
		if index < 0 || index >= len(c.messages) {
			return -1
		}
		if index == 0 && !c.leadingBacklog() {
			return -1
		}
		return index
	}
	return -1
}

// Members returns the selected channel's member rows in the reducer's
// orderedMembers order (PREFIX rank, then nick). A direct message has no
// members. The slice is the cached snapshot Publish last rebuilt; callers must
// not mutate it.
func (c *Controller) Members() []MemberSnapshot {
	return c.members
}

// rebuildConversations recomputes the sidebar snapshot. It is called only from
// Publish.
func (c *Controller) rebuildConversations() {
	keys := irc.SidebarOrderWithNetworks(c.reducer, c.NetworkOrder())
	now := c.now()
	rows := make([]ConversationSnapshot, 0, len(keys))
	for _, key := range keys {
		conversation := c.reducer.Find(key)
		if conversation == nil {
			continue
		}
		rows = append(rows, c.conversationSnapshot(key, conversation, now))
	}
	c.conversations = rows
}

func (c *Controller) conversationSnapshot(key irc.ConversationKey,
	conversation *irc.ConversationState, now time.Time) ConversationSnapshot {
	awayNotify := c.capabilities[key.NetworkID].Contains(irc.CapabilityAwayNotify)
	row := ConversationSnapshot{
		Conversation:     conversation.Target,
		Unread:           conversation.Unread,
		Mention:          conversation.Mentions > 0,
		Direct:           !conversation.IsChannel(),
		NetworkID:        key.NetworkID,
		ConversationID:   irc.ConversationID(key),
		ConversationName: conversation.Target,
		Typing:           c.reducer.DirectPeerIsTyping(key, now),
		Muted:            conversation.Muted,
		Presence:         conversationPresence(c.reducer, conversation, awayNotify),
	}
	// Avatar and bot are peer facts; a channel row leaves both at the zero
	// value, matching ConversationListModel.
	if !conversation.IsChannel() {
		facts := c.reducer.NickPresence(key.NetworkID, key.NormalizedTarget)
		row.Avatar = facts.Avatar()
		row.Bot = facts.IsBot()
	}
	return row
}

// conversationPresence maps the reducer's PeerPresence to the sidebar's
// presence role. A channel row carries no presence. A direct-message row only
// paints a dot when the network negotiated away-notify, the same gate that
// hides another member's away dot; without it the server never pushes AWAY, so
// a visible peer would look permanently online. It mirrors conversationPresence
// in `client/src/controller/snapshots.rs`, whose PeerUnknown case is the zero
// value here so an unreachable peer stays unpainted.
func conversationPresence(reducer *irc.EventReducer, conversation *irc.ConversationState, awayNotify bool) string {
	if conversation.IsChannel() || !awayNotify {
		return ""
	}
	switch reducer.PeerPresence(conversation.Key.NetworkID, conversation.Key.NormalizedTarget) {
	case irc.PeerOnline:
		return "online"
	case irc.PeerAway:
		return "away"
	case irc.PeerUnknown:
		return ""
	}
	return ""
}

// rebuildMessages recomputes the selected transcript snapshot. It is called
// only from Publish.
func (c *Controller) rebuildMessages() {
	if c.selected == nil {
		c.messages = nil
		return
	}
	conversation := c.reducer.Find(*c.selected)
	if conversation == nil {
		c.messages = nil
		return
	}
	rows := make([]MessageSnapshot, 0, len(conversation.Messages))
	// The view renders and groups on Time, so it is handed a display clock:
	// the reducer's stored instant read in the clock's zone, matching
	// MessageListModel::displayTime's toLocalTime.
	location := c.displayLocation()
	parents := c.replyParents(conversation.Messages)
	for _, message := range conversation.Messages {
		replyPreview := ""
		if message.ReplyTo != "" {
			parent, loaded := parents[message.ReplyTo]
			replyPreview = replyLine(loaded, parent.author, parent.text)
		}
		var reactions []ReactionSnapshot
		if set := conversation.Reactions[message.MsgID.Value]; message.MsgID.Value != "" && set != nil {
			for _, chip := range set.Chips() {
				reactions = append(reactions, ReactionSnapshot{Emoji: chip.Emoji, Count: chip.Count, Nicks: chip.Nicks})
			}
		}
		rows = append(rows, MessageSnapshot{
			Author:           message.Author,
			Time:             message.Timestamp.In(location),
			Body:             message.Body,
			Kind:             messageKindName(message.Kind),
			Origin:           originName(message.Origin),
			MsgID:            message.MsgID.Value,
			Sequence:         message.Sequence,
			Mentioned:        c.reducer.IsTranscriptHighlight(conversation.Key.NetworkID, message.Author, message.Kind, message.Body),
			OnlyVisibleToYou: message.OnlyVisibleToYou,
			ReplyTo:          message.ReplyTo,
			ReplyPreview:     replyPreview,
			Reactions:        reactions,
		})
	}
	c.messages = rows
}

type replyParent struct{ author, text string }

// replyParents maps the msgid of each loaded chat line to its author and plain
// text, so a reply can name its parent. It is empty when nothing is a reply.
func (c *Controller) replyParents(messages []irc.ReducedMessage) map[string]replyParent {
	hasReply := false
	for _, message := range messages {
		if message.ReplyTo != "" {
			hasReply = true
			break
		}
	}
	if !hasReply {
		return nil
	}
	parents := make(map[string]replyParent)
	for _, message := range messages {
		if message.MsgID.IsEmpty() || (message.Kind != irc.KindMessage && message.Kind != irc.KindNotice && message.Kind != irc.KindAction) {
			continue
		}
		parents[message.MsgID.Value] = replyParent{author: message.Author, text: irc.PlainIrcText(message.Body)}
	}
	return parents
}

// rebuildMembers recomputes the selected channel's member snapshot. It is
// called only from Publish.
func (c *Controller) rebuildMembers() {
	if c.selected == nil {
		c.members = nil
		return
	}
	ordered := c.reducer.OrderedMembers(*c.selected)
	rows := make([]MemberSnapshot, 0, len(ordered))
	for _, member := range ordered {
		view, ok := c.reducer.MemberView(*c.selected, member.Nick)
		if !ok {
			continue
		}
		rows = append(rows, MemberSnapshot{
			Nick:     view.Nick,
			Label:    view.Label,
			Status:   view.Status,
			Away:     view.IsAway(),
			Account:  view.Account,
			Bot:      view.Bot,
			Realname: view.Realname,
			Userhost: view.Userhost,
			Labels:   view.Labels,
		})
	}
	c.members = rows
}

// messageKindName maps a reducer MessageKind to the transcript role string. It
// mirrors kindString in `client/src/controller/snapshots.rs`.
func messageKindName(kind irc.MessageKind) string {
	switch kind {
	case irc.KindAction:
		return "action"
	case irc.KindEvent, irc.KindError:
		return "event"
	case irc.KindWhois:
		return "whois"
	case irc.KindNotice:
		return "notice"
	case irc.KindMessage:
		return "message"
	}
	return "message"
}

// originName maps a reducer Origin to the transcript role string. It mirrors
// the OriginRole mapping in `client/src/controller/snapshots.rs`.
func originName(origin irc.Origin) string {
	if origin == irc.OriginReplay {
		return "replay"
	}
	return "live"
}

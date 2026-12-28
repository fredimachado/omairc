// Looks after one channel: gives ops to friends, kicks floods, and adds entries to the menus.
// It works only while you have ops there. Change the network, the channel and the names.
// @read Libera/#my-channel
// @moderate Libera/#my-channel
// @moderate here
// @menu
// @ask

const FRIENDS = ["alice", "bob"];
const LINES = 6, SECONDS = 4;
const recent = new Map();

function on_join(e) {
    // Anyone can take a friend's nick. Use this only where nicks are registered and enforced.
    if (e.my_op && FRIENDS.includes(e.nick.toLowerCase())) mode(e.network, e.target, "+o", e.nick);
}

function on_text(e) {
    const times = (recent.get(e.nick) ?? []).filter((time) => e.time - time < SECONDS);
    times.push(e.time);
    recent.set(e.nick, times);
    if (recent.size > 500) recent.clear();
    if (times.length < LINES || !e.my_op || e.op) return;
    recent.delete(e.nick);
    const floods = get_var("floods", 0) + 1;
    set_var("floods", floods);
    kick(e.network, e.target, e.nick, `flood (number ${floods} here)`);
}

// Right-click a nick in the member list.
function menu_nick_give_voice(e) {
    mode(e.network, e.target, "+v", e.nick);
}

function menu_nick_kick_with_a_reason(e) {
    ask(`Why kick ${e.nick}?`, "kick_for");
}

function kick_for(e) {
    if (e.answer !== null) kick(e.network, e.target, e.nick, e.answer);
}

// Acts on words you do not want in one channel: a warning first, then a kick, then a ban.
// It leaves people with a rank alone and works only while you have ops there. List the words below.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel
// @moderate Libera/#my-channel

const WORDS = new Set(["badword", "worseword"]);
const strikes = new Map();

function on_text(e) {
    if (!e.my_op || e.rank) return;
    if (!e.text.toLowerCase().split(/[^\p{L}\p{N}]+/u).some((word) => WORDS.has(word))) return;
    if (strikes.size > 500) strikes.clear();
    const count = (strikes.get(e.nick) ?? 0) + 1;
    strikes.set(e.nick, count);
    if (count === 1) return reply(`${e.nick}, please mind your language`);
    if (count > 2) ban(e.network, e.target, e.nick);
    kick(e.network, e.target, e.nick, "language");
}

// Counts the lines each person writes in one channel. /top shows you the five who write most.
// It counts from when Omairc opened.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel

const lines = new Map();

function on_text(e) {
    if (lines.size > 2000) lines.clear();
    lines.set(e.nick, (lines.get(e.nick) ?? 0) + 1);
}

function cmd_top(e) {
    const top = [...lines].sort((a, b) => b[1] - a[1]).slice(0, 5);
    echo(short(top.map(([nick, count]) => `${nick} ${count}`).join(", ") || "Nobody has written yet"));
}

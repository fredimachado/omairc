// Adds /remind. The reminder shows, to you alone, in the conversation where you set it.
// Example: /remind 10m tea, or /remind 1h30m call back
// It holds ten at a time, for up to a day, and forgets them when Omairc closes.

function cmd_remind(e) {
    const { seconds, text } = read(e.args);
    if (!text || seconds < 1 || seconds > 86400) return echo("Usage: /remind 1h30m call back. A day at most");
    timer(`reminder ${e.time} ${random(1, 1000000)}`, seconds, "remind");
    echo(`Will remind you in ${e.args.split(" ")[0]}`);
}

// A timer's function gets the fields of the call that set it.
function remind(e) {
    echo(`Reminder: ${read(e.args).text}`);
}

function read(args) {
    const [, h = 0, m = 0, s = 0, text] = args.match(/^(?=\d)(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?\s+(.+)$/) ?? [];
    return { seconds: h * 3600 + m * 60 + Number(s), text };
}

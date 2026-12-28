// Adds /tempban. It bans and kicks somebody, and lifts the ban later.
// Example: /tempban bob 10m take a break
// It lifts the ban only if Omairc is still open then. A day is the longest it can wait.
// Change the network and the channel in the line below. Use the network name in the sidebar.
// @moderate Libera/#my-channel

const SIZES = { m: 60, h: 3600 };

function cmd_tempban(e) {
    const [, nick, count, unit, reason = ""] = e.args.match(/^(\S+) (\d+)([mh])(?: (.+))?$/) ?? [];
    const seconds = count * SIZES[unit];
    if (!(seconds >= 60 && seconds <= 86400)) return echo("Usage: /tempban nick 10m reason. A day at most");
    ban(e.network, e.target, nick);
    kick(e.network, e.target, nick, reason);
    timer(`lift ${nick}`, seconds, "lift");
}

function lift(e) {
    // ban() writes a nick as this mask.
    mode(e.network, e.target, "-b", `${e.args.split(" ")[0]}!*@*`);
}

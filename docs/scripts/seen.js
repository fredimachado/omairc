// Adds /seen nick. It tells you when somebody last spoke in one channel, also before a restart.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel

// A script has 100 variables, so each one holds several nicks.
const GROUPS = 50, EACH = 15;

function group(nick) {
    let sum = 0;
    for (const letter of nick) sum += letter.charCodeAt(0);
    return `group ${sum % GROUPS}`;
}

const load = (name) => new Map(JSON.parse(get_var(name, "[]")));

function on_text(e) {
    const nick = e.nick.toLowerCase();
    const times = load(group(nick));
    times.delete(nick);
    times.set(nick, e.time);
    set_var(group(nick), JSON.stringify([...times].slice(-EACH)));
}

function cmd_seen(e) {
    const nick = e.args.toLowerCase();
    if (!nick) return echo("Usage: /seen nick");
    const time = load(group(nick)).get(nick);
    echo(time ? `${e.args} last spoke ${ago(e.time - time)} ago` : `Have not seen ${e.args} speak`);
}

function ago(seconds) {
    for (const [name, size] of [["day", 86400], ["hour", 3600], ["minute", 60]]) {
        const count = Math.floor(seconds / size);
        if (count) return `${count} ${name}${count === 1 ? "" : "s"}`;
    }
    return "less than a minute";
}

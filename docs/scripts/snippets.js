// Saves lines you send often.
// /save hello Hi, how can I help?    saves a line
// /snip hello                        sends it to the conversation where you type it
// /snips                             lists the names
// /forget hello                      deletes it
// @send here

const names = () => JSON.parse(get_var("names", "[]"));

function cmd_save(e) {
    const [, name, text] = e.args.match(/^(\S+)\s+(.+)$/) ?? [];
    if (!text) return echo("Usage: /save name the text");
    set_var("names", JSON.stringify([...new Set([...names(), name])].sort()));
    set_var(`text ${name}`, text);
    echo(`Saved ${name}`);
}

function cmd_snip(e) {
    const text = get_var(`text ${e.args}`);
    text === undefined ? echo(`Nothing is saved as ${e.args}. /snips lists the names`) : reply(text);
}

function cmd_snips(e) {
    echo(short(names().join(", ") || "Nothing is saved. /save name the text"));
}

function cmd_forget(e) {
    set_var("names", JSON.stringify(names().filter((name) => name !== e.args)));
    set_var(`text ${e.args}`, null);
    echo(`Forgot ${e.args}`);
}

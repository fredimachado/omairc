// Counts thanks in one channel. "alice++" adds one, "alice--" takes one, "!karma alice" asks.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel

function on_text(e) {
    const [, name, step] = e.text.trim().match(/^([^\s+]{2,30}?)(\+\+|--)$/) ?? [];
    if (name && name.toLowerCase() !== e.nick.toLowerCase()) {
        const karma = count(name) + (step === "++" ? 1 : -1);
        // A script has 100 variables, so a name back at zero gives its place up.
        set_var(name.toLowerCase(), karma || null);
        return reply(`${name} has ${karma}`);
    }
    const asked = e.text.match(/^!karma (\S{2,30})$/)?.[1];
    if (asked) reply(`${asked} has ${count(asked)}`);
}

const count = (name) => get_var(name.toLowerCase(), 0);

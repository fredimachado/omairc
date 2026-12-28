// Keeps a channel's quotes. People with a rank add one with "!addquote text".
// Anybody can ask with "!quote" or "!quote 3". You delete one with /delquote 3.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel

const MOST = 90;

const numbers = () => Array.from({ length: MOST }, (_, index) => index + 1);
const quote = (number) => get_var(`quote ${number}`);

function on_text(e) {
    const text = e.text.match(/^!addquote (.+)$/)?.[1];
    if (text) {
        if (!e.rank) return;
        const free = numbers().find((number) => quote(number) === undefined);
        if (!free) return reply("The list is full");
        set_var(`quote ${free}`, text);
        return reply(`Added quote ${free}`);
    }
    const asked = e.text.match(/^!quote(?: (\d+))?$/);
    if (!asked) return;
    const found = numbers().filter((number) => quote(number) !== undefined && (!asked[1] || number === Number(asked[1])));
    if (!found.length) return reply("There is no such quote");
    const number = found[random(0, found.length - 1)];
    reply(short(`Quote ${number}: ${quote(number)}`));
}

function cmd_delquote(e) {
    if (quote(e.args) === undefined) return echo("Usage: /delquote 3");
    set_var(`quote ${e.args}`, null);
    echo(`Deleted quote ${e.args}`);
}

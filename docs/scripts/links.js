// Remembers the last links posted in one channel. /links shows them to you alone.
// It forgets them when Omairc closes.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel

const MOST = 10;
let links = [];

function on_text(e) {
    for (const link of e.text.match(/https?:\/\/\S+/g) ?? []) {
        links = links.filter((old) => old.link !== link);
        links.push({ link, nick: e.nick });
    }
    links = links.slice(-MOST);
}

function cmd_links(e) {
    if (!links.length) echo("No links yet");
    for (const { link, nick } of links) echo(short(`${nick}: ${link}`));
}

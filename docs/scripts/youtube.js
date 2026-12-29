// Shows you the title of each YouTube link posted in one channel. Nobody else sees it.
// YouTube learns which videos were posted, as it would if you opened them.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @web www.youtube.com

const LINK = /(?:youtube\.com\/(?:watch\?(?:\S*&)?v=|shorts\/)|youtu\.be\/)([\w-]{11})/;

function on_text(e) {
    const id = e.text.match(LINK)?.[1];
    if (id) web_get(`https://www.youtube.com/oembed?format=json&url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3D${id}`, "show");
}

function show(e) {
    if (e.status !== 200) return;
    const video = JSON.parse(e.body);
    echo(short(`${video.title} (${video.author_name})`));
}

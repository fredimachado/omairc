// Gives voice to everybody who joins one channel. It works only while you have ops there.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @moderate Libera/#my-channel

function on_join(e) {
    if (e.my_op && !e.me) mode(e.network, e.target, "+v", e.nick);
}

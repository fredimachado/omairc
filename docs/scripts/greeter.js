// Greets people who join one channel, at most once a minute.
// Change the network and the channel in both lines below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel

let quiet = false;

function on_join(e) {
    if (e.me || quiet) return;
    reply(`Welcome, ${e.nick}`);
    quiet = true;
    timer("quiet", 60, "speak_again");
}

function speak_again(e) {
    quiet = false;
}

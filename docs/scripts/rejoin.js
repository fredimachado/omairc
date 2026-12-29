// Joins one channel again ten seconds after somebody kicks you, three times at most.
// Many channels ban people for this. Use it only where it is welcome.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @join Libera/#my-channel

let kicks = 0;

function on_kick(e) {
    if (e.kicked.toLowerCase() !== e.my_nick.toLowerCase()) return;
    kicks += 1;
    if (kicks > 3) return echo("Kicked again, so it will not join any more");
    timer("again", 10, "again");
}

function again(e) {
    join(e.network, e.target);
}

// A guessing game for one channel. /guess starts it. People write numbers from 1 to 100.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel

let secret = 0;
let tries = 0;

function cmd_guess(e) {
    secret = random(1, 100);
    tries = 0;
    reply("I have a number from 1 to 100. What is it?");
}

function on_text(e) {
    if (!secret || !/^\d{1,3}$/.test(e.text)) return;
    const guess = Number(e.text);
    tries += 1;
    if (guess !== secret) return reply(`${guess} is too ${guess < secret ? "low" : "high"}`);
    reply(`${e.nick} got it in ${tries} ${tries === 1 ? "try" : "tries"}. It was ${secret}`);
    secret = 0;
}

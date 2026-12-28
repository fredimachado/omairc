// Adds /choose, /coin and /8ball. The answer goes to the conversation where you type it.
// Example: /choose pizza, sushi, leftovers
// @send here

const ANSWERS = ["Yes.", "No.", "Very likely.", "I doubt it.", "Ask again later.", "Without a doubt.", "Do not count on it."];

const pick = (list) => list[random(0, list.length - 1)];

function cmd_choose(e) {
    const options = e.args.split(",").map((option) => option.trim()).filter(Boolean);
    if (options.length < 2) return echo("Usage: /choose one, two, three");
    reply(short(`From ${options.join(", ")}: ${pick(options)}`));
}

function cmd_coin(e) {
    reply(`flips a coin: ${pick(["heads", "tails"])}`);
}

function cmd_8ball(e) {
    reply(short(`${e.args} ${pick(ANSWERS)}`));
}

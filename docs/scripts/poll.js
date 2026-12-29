// Runs a poll in one channel. Type the commands in that channel.
// /poll Lunch? | pizza | sushi    starts it. People vote with "!vote 1"
// /endpoll                        shows the result
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel

let poll = null;

function cmd_poll(e) {
    const [question, ...options] = e.args.split("|").map((part) => part.trim()).filter(Boolean);
    if (options.length < 2 || options.length > 9) return echo("Usage: /poll Lunch? | pizza | sushi");
    poll = { question, options, votes: new Map() };
    const list = options.map((option, index) => `${index + 1} ${option}`).join(", ");
    reply(short(`Poll: ${question} ${list}. Vote with !vote and the number`));
}

function on_text(e) {
    const vote = Number(e.text.match(/^!vote ([1-9])$/)?.[1]);
    if (poll && vote <= poll.options.length) poll.votes.set(e.nick, vote);
}

function cmd_endpoll(e) {
    if (!poll) return echo("No poll is running");
    const votes = [...poll.votes.values()];
    const result = poll.options.map((option, index) => `${option} ${votes.filter((vote) => vote === index + 1).length}`);
    reply(short(`Result: ${poll.question} ${result.join(", ")}`));
    poll = null;
}

// Answers direct messages while you are busy, once an hour to each person.
// /busy In a meeting until 3    starts it
// /busy                         stops it
// It stays on when Omairc closes. Change the network in both lines below.
// @read Libera/@direct
// @send Libera/@direct

const AGAIN = 3600;
const answered = new Map();

function cmd_busy(e) {
    set_var("message", e.args || null);
    answered.clear();
    echo(e.args ? `Will answer: ${e.args}` : "Stopped answering");
}

function on_text(e) {
    const message = get_var("message");
    if (!message || e.time - (answered.get(e.nick) ?? 0) < AGAIN) return;
    if (answered.size > 500) answered.clear();
    answered.set(e.nick, e.time);
    reply(short(`(automatic) ${message}`));
}

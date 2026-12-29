// Answers "!faq topic" in one channel, at most once every 30 seconds for each topic.
// Write your own answers below.
// Change the network and the channel in each line below. Use the network name in the sidebar.
// @read Libera/#my-channel
// @send Libera/#my-channel

const ANSWERS = {
    rules: "Be kind, and stay on topic.",
    paste: "Please use a paste site for more than three lines.",
};
const last = new Map();

function on_text(e) {
    const topic = e.text.match(/^!faq(?: (\S+))?$/i);
    if (!topic) return;
    const name = (topic[1] ?? "").toLowerCase();
    const known = Object.hasOwn(ANSWERS, name);
    const key = known ? name : "";
    if (e.time - (last.get(key) ?? 0) < 30) return;
    last.set(key, e.time);
    reply(known ? ANSWERS[name] : `Topics: ${Object.keys(ANSWERS).join(", ")}`);
}

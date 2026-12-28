// Adds /define. It shows what an English word means, to you alone.
// Example: /define channel
// @web api.dictionaryapi.dev

const MOST = 3;

function cmd_define(e) {
    if (!e.args) return echo("Usage: /define channel");
    web_get(`https://api.dictionaryapi.dev/api/v2/entries/en/${encodeURIComponent(e.args)}`, "show");
}

function show(e) {
    if (e.status === 404) return echo(`No meaning found for ${e.args}`);
    if (e.status !== 200) return echo(short(`The dictionary did not answer: ${e.error || e.status}`));
    const meanings = JSON.parse(e.body).flatMap((entry) => entry.meanings);
    for (const { partOfSpeech, definitions } of meanings.slice(0, MOST)) {
        echo(short(`${e.args} (${partOfSpeech}): ${definitions[0].definition}`));
    }
}

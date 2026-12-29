// Adds /wiki. It shows the start of a Wikipedia article to you alone.
// Example: /wiki Internet Relay Chat
// @web en.wikipedia.org

function cmd_wiki(e) {
    if (!e.args) return echo("Usage: /wiki Internet Relay Chat");
    web_get(`https://en.wikipedia.org/api/rest_v1/page/summary/${encodeURIComponent(e.args.replaceAll(" ", "_"))}`, "show");
}

function show(e) {
    if (e.status === 404) return echo(`Wikipedia has no article named ${e.args}`);
    if (e.status !== 200) return echo(short(`Wikipedia did not answer: ${e.error || e.status}`));
    const page = JSON.parse(e.body);
    echo(short(`${page.title}: ${page.extract}`));
    echo(short(page.content_urls.desktop.page));
}

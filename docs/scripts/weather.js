// Adds /weather <place>. It asks one web site, wttr.in, and shows the answer to you alone.
// @web wttr.in

function cmd_weather(e) {
    if (!e.args) return echo("Usage: /weather <place>");
    web_get(`https://wttr.in/${encodeURIComponent(e.args)}?format=3`, "show_weather");
}

function show_weather(e) {
    echo(e.status === 200 ? e.body.trim() : `No weather for ${e.args}: ${e.error || e.status}`);
}

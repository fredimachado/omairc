// Adds /news. It shows the top three stories on Hacker News to you alone.
// @web hacker-news.firebaseio.com

const SITE = "https://hacker-news.firebaseio.com/v0";

function cmd_news(e) {
    web_get(`${SITE}/topstories.json?orderBy=%22%24key%22&limitToFirst=3`, "stories");
}

function stories(e) {
    if (e.status !== 200) return echo(short(`Hacker News did not answer: ${e.error || e.status}`));
    for (const id of Object.values(JSON.parse(e.body))) web_get(`${SITE}/item/${Number(id)}.json`, "story");
}

function story(e) {
    if (e.status !== 200) return;
    const { title, score, id } = JSON.parse(e.body);
    echo(short(`${title} (${score} points) https://news.ycombinator.com/item?id=${id}`));
}

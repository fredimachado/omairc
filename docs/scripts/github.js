// Adds /issue. It shows the title and state of a public GitHub issue or pull request to you alone.
// Example: /issue rust-lang/rust#1
// @web api.github.com

function cmd_issue(e) {
    const [, repo, number] = e.args.match(/^([\w.-]+\/[\w.-]+)#(\d+)$/) ?? [];
    if (!repo) return echo("Usage: /issue owner/repo#12");
    web_get(`https://api.github.com/repos/${repo}/issues/${number}`, "show");
}

function show(e) {
    if (e.status === 404) return echo(`${e.args} does not exist, or is private`);
    if (e.status !== 200) return echo(short(`GitHub did not answer: ${e.error || e.status}`));
    const issue = JSON.parse(e.body);
    echo(short(`${e.args} (${issue.state}): ${issue.title}, by ${issue.user.login}`));
    echo(short(issue.html_url));
}

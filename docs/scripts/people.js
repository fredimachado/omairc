// Adds /ops, which lists who has ops here, and /people, which counts the ranks.
// Both answers show to you alone.
// @read here

function cmd_ops(e) {
    members(e.network, e.target, "show_ops");
}

function show_ops(e) {
    const ops = e.members.filter((member) => member.op).map((member) => member.rank + member.nick);
    echo(short(ops.join(" ") || "Nobody has ops here"));
}

function cmd_people(e) {
    members(e.network, e.target, "show_people");
}

function show_people(e) {
    const ranks = new Map();
    for (const { rank } of e.members) ranks.set(rank, (ranks.get(rank) ?? 0) + 1);
    const counts = [...ranks].map(([rank, count]) => `${count} ${rank || "without a rank"}`);
    echo(short(`${e.count} people: ${counts.join(", ")}`));
}

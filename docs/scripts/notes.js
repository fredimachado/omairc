// Keeps a private note about a nick. Right-click a nick to write or read one, or type
// /note nick to read it. An empty note deletes it. The notes are saved as plain text on this computer.
// @menu
// @ask

const key = (network, nick) => `${network} ${nick.toLowerCase()}`;

function menu_nick_write_a_note(e) {
    ask(`A note about ${e.nick}:`, "save");
}

function save(e) {
    if (e.answer === null) return;
    set_var(key(e.network, e.nick), e.answer.trim() || null);
    echo(e.answer.trim() ? `Saved a note about ${e.nick}` : `Deleted the note about ${e.nick}`);
}

function menu_nick_read_the_note(e) {
    show(e, e.nick);
}

function cmd_note(e) {
    e.args ? show(e, e.args) : echo("Usage: /note nick");
}

function show(e, nick) {
    echo(short(`${nick}: ${get_var(key(e.network, nick), "no note yet")}`));
}

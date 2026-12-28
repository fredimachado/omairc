// Adds /dice [sides], and answers in the conversation where you type it.
// @send here

function cmd_dice(e) {
    const sides = Number(e.args || 6);
    const rolls = get_var("rolls", 0) + 1;
    set_var("rolls", rolls);
    reply(`rolls a ${random(1, sides)} out of ${sides} (roll ${rolls})`);
}

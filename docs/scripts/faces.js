// Adds /shrug, /tableflip, /unflip, /lenny and /disapprove. Any text you add goes in front.
// Example: /shrug no idea
// @send here

const add = (e, face) => reply(e.args ? `${e.args} ${face}` : face);

function cmd_shrug(e) { add(e, "\u00af\\_(\u30c4)_/\u00af"); }
function cmd_tableflip(e) { add(e, "(\u256f\u00b0\u25a1\u00b0)\u256f\ufe35 \u253b\u2501\u253b"); }
function cmd_unflip(e) { add(e, "\u252c\u2500\u252c \u30ce( \u309c-\u309c\u30ce)"); }
function cmd_lenny(e) { add(e, "( \u0361\u00b0 \u035c\u0296 \u0361\u00b0)"); }
function cmd_disapprove(e) { add(e, "\u0ca0_\u0ca0"); }

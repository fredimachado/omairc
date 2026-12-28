// Adds /calc. It shows the answer to you alone.
// Example: /calc 2 * (3 + 4) ^ 2, or /calc sqrt(2) * pi

const NAMES = { pi: Math.PI, e: Math.E };
const CALLS = {
    sqrt: Math.sqrt, abs: Math.abs, round: Math.round, floor: Math.floor, ceil: Math.ceil,
    sin: Math.sin, cos: Math.cos, tan: Math.tan, ln: Math.log, log: Math.log10,
};

function cmd_calc(e) {
    if (!e.args) return echo("Usage: /calc 2 * (3 + 4) ^ 2");
    const tokens = e.args.toLowerCase().match(/(\d+\.?\d*|\.\d+)|[a-z]+|\S/g);
    const next = (wanted) => tokens[0] === wanted && tokens.shift();

    function sum() {
        let value = product();
        for (;;) {
            if (next("+")) value += product();
            else if (next("-")) value -= product();
            else return value;
        }
    }
    function product() {
        let value = signed();
        for (;;) {
            if (next("*")) value *= signed();
            else if (next("/")) value /= signed();
            else if (next("%")) value %= signed();
            else return value;
        }
    }
    function signed() {
        return next("-") ? -signed() : power();
    }
    function power() {
        const base = single();
        return next("^") ? base ** signed() : base;
    }
    function single() {
        const token = tokens.shift() ?? "the end";
        if (token === "(" || Object.hasOwn(CALLS, token)) {
            if (token !== "(" && !next("(")) throw `${token} needs ( after it`;
            const value = sum();
            if (!next(")")) throw "a ) is missing";
            return token === "(" ? value : CALLS[token](value);
        }
        if (Object.hasOwn(NAMES, token)) return NAMES[token];
        if (!/^[\d.]+$/.test(token)) throw `did not expect ${token}`;
        return Number(token);
    }

    try {
        const value = sum();
        if (tokens.length) throw `did not expect ${tokens[0]}`;
        echo(short(`${e.args} = ${Number(value.toPrecision(12))}`));
    } catch (problem) {
        echo(short(`Cannot work that out: ${problem}`));
    }
}

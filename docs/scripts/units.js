// Adds /units. It converts between units and shows the answer to you alone.
// Example: /units 10 km mi, or /units 72 f c

const KINDS = [
    { mm: 0.001, cm: 0.01, m: 1, km: 1000, in: 0.0254, ft: 0.3048, yd: 0.9144, mi: 1609.344 },
    { g: 1, kg: 1000, oz: 28.349523125, lb: 453.59237, st: 6350.29318 },
    { ml: 0.001, l: 1, cup: 0.2365882365, pint: 0.473176473, gal: 3.785411784 },
    { kb: 1000, mb: 1e6, gb: 1e9, tb: 1e12, kib: 1024, mib: 1024 ** 2, gib: 1024 ** 3, tib: 1024 ** 4 },
    { kmh: 1, mph: 1.609344, ms: 3.6, kn: 1.852 },
];

function convert(amount, from, to) {
    if (from === "c" && to === "f") return amount * 9 / 5 + 32;
    if (from === "f" && to === "c") return (amount - 32) * 5 / 9;
    const kind = KINDS.find((units) => Object.hasOwn(units, from) && Object.hasOwn(units, to));
    return kind && amount * kind[from] / kind[to];
}

function cmd_units(e) {
    const [, amount, from, to] = e.args.toLowerCase().match(/^(-?[\d.]+)\s*([a-z]+)\s+(?:(?:to|in)\s+)?([a-z]+)$/) ?? [];
    const value = amount && convert(Number(amount), from, to);
    if (!Number.isFinite(value)) {
        const names = KINDS.map((units) => Object.keys(units).join(" ")).join(", ");
        return echo(`Usage: /units 10 km mi. It knows ${names}, c f`);
    }
    echo(`${amount} ${from} = ${Number(value.toPrecision(6))} ${to}`);
}

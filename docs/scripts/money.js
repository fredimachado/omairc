// Adds /money. It converts at the European Central Bank's daily rates and shows you the answer.
// Example: /money 100 usd eur
// @web api.frankfurter.dev

function cmd_money(e) {
    const [, amount, from, to] = e.args.toUpperCase().match(/^([\d.]+)\s*([A-Z]{3})\s+(?:(?:TO|IN)\s+)?([A-Z]{3})$/) ?? [];
    if (!(Number(amount) > 0) || from === to) return echo("Usage: /money 100 usd eur");
    web_get(`https://api.frankfurter.dev/v1/latest?amount=${amount}&from=${from}&to=${to}`, "show");
}

function show(e) {
    if (e.status === 404 || e.status === 422) return echo("One of those currencies is not in the list");
    if (e.status !== 200) return echo(short(`No rates: ${e.error || e.status}`));
    const { amount, base, date, rates } = JSON.parse(e.body);
    const [[to, value]] = Object.entries(rates);
    echo(`${amount} ${base} = ${value} ${to} (${date})`);
}

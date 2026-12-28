# Example scripts

Copy a script into your scripts folder, then type `/script allow <name>` twice. The first time
shows what it asks for. `/script` tells you where the folder is. The [guide](../scripting.md)
explains how to write your own.

These work as they are:

| Script | What it adds |
|---|---|
| [calc](calc.js) | `/calc 2 * (3 + 4)` |
| [units](units.js) | `/units 10 km mi` |
| [money](money.js) | `/money 100 usd eur`, from api.frankfurter.dev |
| [weather](weather.js) | `/weather Lisbon`, from wttr.in |
| [wiki](wiki.js) | `/wiki Internet Relay Chat`, from Wikipedia |
| [define](define.js) | `/define channel`, from dictionaryapi.dev |
| [github](github.js) | `/issue owner/repo#12`, from GitHub |
| [news](news.js) | `/news`, the top of Hacker News |
| [remind](remind.js) | `/remind 10m tea` |
| [notes](notes.js) | Private notes about a nick, in the right-click menu |
| [snippets](snippets.js) | `/save` and `/snip` for lines you send often |
| [people](people.js) | `/ops` and `/people` for the channel you are in |
| [choices](choices.js) | `/choose a, b, c`, `/coin` and `/8ball` |
| [dice](dice.js) | `/dice 20` |
| [faces](faces.js) | `/shrug`, `/tableflip` and three more |

These need your network and channel in their first lines:

| Script | What it does |
|---|---|
| [autoreply](autoreply.js) | Answers direct messages while you are busy |
| [links](links.js) | `/links` lists the last links posted |
| [seen](seen.js) | `/seen nick` tells when somebody last spoke |
| [stats](stats.js) | `/top` shows who writes most |
| [youtube](youtube.js) | Shows you the title of each YouTube link |
| [rejoin](rejoin.js) | Joins again after a kick |
| [greeter](greeter.js) | Greets people who join |
| [faq](faq.js) | Answers `!faq topic` |
| [karma](karma.js) | Counts `alice++` |
| [quotes](quotes.js) | Keeps quotes with `!addquote` and `!quote` |
| [poll](poll.js) | `/poll Lunch? \| pizza \| sushi` |
| [guess](guess.js) | A number guessing game |

These also need ops in the channel:

| Script | What it does |
|---|---|
| [moderator](moderator.js) | Ops for friends, kicks for floods, and menu entries |
| [auto-voice](auto-voice.js) | Voice for everybody who joins |
| [word-filter](word-filter.js) | A warning, a kick, then a ban for words you list |
| [tempban](tempban.js) | `/tempban nick 10m reason` |

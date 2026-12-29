//! Every script in `docs/scripts/`, doing its job in the real demo with the permissions it asks for.

use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use crate::irc::command::ComposerSurface;
use crate::scripting::link::{Launcher, Link, WebReply};
use crate::scripting::tests::EngineThread;
use crate::util::testdir::TempDir;

use super::fixture::{bodies, Fixture, OMARCHY};
use super::scripts::{until, with_script};

/// A web of the pages listed: a part of the address, the status, and the body.
struct Web(&'static [(&'static str, u16, &'static str)]);

impl Launcher for Web {
    fn launch(&self, script: &str) -> io::Result<Link> {
        EngineThread.launch(script)
    }

    fn web_get(&self, url: &str, _host: &str) -> Receiver<WebReply> {
        let (reply, waiting) = mpsc::channel();
        let page = self.0.iter().find(|(part, ..)| url.contains(part));
        let (_, status, body) = page.unwrap_or(&("", 404, "{}"));
        reply.send(Ok((*status, (*body).to_owned()))).unwrap();
        waiting
    }
}

struct Example {
    fixture: Fixture,
    _dir: TempDir,
}

impl Example {
    fn new(name: &str) -> Self {
        Self::with(name, &[], EngineThread)
    }

    /// Runs the example in #omarchy, with some of its text changed first.
    fn with(name: &str, changes: &[(&str, &str)], launcher: impl Launcher + 'static) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../docs/scripts/{name}.js"));
        let mut source = std::fs::read_to_string(path).unwrap();
        source = source.replace("Libera/#my-channel", "omarchy/#omarchy").replace("Libera/@direct", "omarchy/@direct");
        for (from, to) in changes {
            assert!(source.contains(from), "{name} has no {from}");
            source = source.replace(from, to);
        }
        let (fixture, dir) = with_script(launcher, &source);
        Self { fixture, _dir: dir }
    }

    /// The user types `line`, and the script shows `answer`.
    fn shows(&mut self, line: &str, answer: &str) {
        self.types(line);
        self.shown(answer);
    }

    fn types(&mut self, line: &str) {
        self.fixture.clear_frames(OMARCHY);
        assert!(self.fixture.controller.submit(ComposerSurface::Conversation, line), "{line}");
    }

    fn shown(&mut self, answer: &str) {
        let line = format!("[s] {answer}");
        until(&mut self.fixture, |f| bodies(&f.controller).iter().any(|body| body.starts_with(&line)));
    }

    /// The user types `line`, and `frame` goes to the server.
    fn sends(&mut self, line: &str, frame: &str) {
        self.types(line);
        self.sent(frame);
    }

    fn sent(&mut self, frame: &str) {
        until(&mut self.fixture, |f| f.frames(OMARCHY).iter().any(|sent| sent.trim_end().ends_with(frame)));
    }

    /// `nick` writes `text` in the channel.
    fn hears(&mut self, nick: &str, text: &str) {
        self.fixture.clear_frames(OMARCHY);
        self.line(&format!(":{nick}!u@host PRIVMSG #omarchy :{text}"));
    }

    fn line(&mut self, line: &str) {
        self.fixture.deliver(OMARCHY, line);
    }

    /// Lets the script finish what it has, and checks that nothing went to the server.
    fn sends_nothing(&mut self) {
        for _ in 0..100 {
            self.fixture.controller.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
        let frames = self.fixture.frames(OMARCHY);
        let sent: Vec<_> = frames.iter().filter(|f| ["PRIVMSG", "KICK", "MODE", "JOIN"].iter().any(|verb| f.contains(verb))).collect();
        assert!(sent.is_empty(), "{sent:?}");
    }

    fn answers(&mut self, answer: &str) {
        until(&mut self.fixture, |f| f.controller.has_script_question());
        let question = self.fixture.controller.take_script_question().unwrap();
        self.fixture.controller.answer_script_question(question, Some(answer.to_owned()));
    }

    fn picks(&mut self, label: &str, nick: &str) {
        self.fixture.clear_frames(OMARCHY);
        let entries = self.fixture.controller.script_menu(OMARCHY, "#omarchy", Some(nick));
        let entry = entries.iter().find(|entry| entry.label == label).unwrap();
        self.fixture.controller.run_script_menu(entry, OMARCHY, "#omarchy", Some(nick));
    }
}

#[test]
fn calc_and_units() {
    let mut calc = Example::new("calc");
    for (sum, answer) in [
        ("2 * (3 + 4) ^ 2", "98"),
        ("-2 ^ 2", "-4"),
        ("2 ^ 3 ^ 2", "512"),
        ("10 - 4 - 3", "3"),
        ("0.1 + 0.2", "0.3"),
        ("sqrt(16) / .5", "8"),
        ("round(PI)", "3"),
    ] {
        calc.shows(&format!("/calc {sum}"), &format!("{sum} = {answer}"));
    }
    calc.shows("/calc 2 +", "Cannot work that out: did not expect the end");
    calc.shows("/calc (2", "Cannot work that out: a ) is missing");
    calc.shows("/calc 2 2", "Cannot work that out: did not expect 2");
    calc.shows("/calc constructor", "Cannot work that out: did not expect constructor");

    let mut units = Example::new("units");
    units.shows("/units 10 km mi", "10 km = 6.21371 mi");
    units.shows("/units 72 f in c", "72 f = 22.2222 c");
    units.shows("/units 1 gib to mb", "1 gib = 1073.74 mb");
    units.shows("/units 1 kg km", "Usage");
}

#[test]
fn choices_faces_and_dice() {
    let mut choices = Example::new("choices");
    choices.sends("/choose a, a", "PRIVMSG #omarchy :From a, a: a");
    choices.shows("/choose a", "Usage");
    choices.types("/coin");
    until(&mut choices.fixture, |f| f.frames(OMARCHY).iter().any(|sent| sent.contains("flips a coin: ")));
    choices.types("/8ball Will it work?");
    until(&mut choices.fixture, |f| f.frames(OMARCHY).iter().any(|sent| sent.contains(":Will it work? ")));

    let mut faces = Example::new("faces");
    faces.sends("/shrug no idea", "PRIVMSG #omarchy :no idea \u{af}\\_(\u{30c4})_/\u{af}");
    faces.sends("/disapprove", "PRIVMSG #omarchy :\u{ca0}_\u{ca0}");

    let mut dice = Example::new("dice");
    dice.sends("/dice 1", "PRIVMSG #omarchy :rolls a 1 out of 1 (roll 1)");
}

#[test]
fn remind_shows_where_it_was_set() {
    let mut remind = Example::new("remind");
    remind.shows("/remind 1s tea is ready", "Will remind you in 1s");
    remind.shown("Reminder: tea is ready");
    for wrong in ["/remind tea", "/remind 10m", "/remind 25h tea", "/remind 0s tea"] {
        remind.fixture.controller.submit(ComposerSurface::Conversation, "/clear");
        remind.shows(wrong, "Usage");
    }
}

#[test]
fn notes_and_snippets() {
    let mut notes = Example::new("notes");
    notes.picks("Write a note", "Bob");
    notes.answers("owes me a coffee");
    notes.shown("Saved a note about Bob");
    notes.shows("/note bob", "bob: owes me a coffee");
    notes.picks("Read the note", "Bob");
    notes.shown("Bob: owes me a coffee");
    notes.picks("Write a note", "bob");
    notes.answers("");
    notes.shown("Deleted the note");
    notes.shows("/note BOB", "BOB: no note yet");

    let mut snippets = Example::new("snippets");
    snippets.shows("/snips", "Nothing is saved");
    snippets.shows("/save hello Hi, how can I help?", "Saved hello");
    snippets.shows("/save bye See you", "Saved bye");
    snippets.sends("/snip hello", "PRIVMSG #omarchy :Hi, how can I help?");
    snippets.shows("/snips", "bye, hello");
    snippets.shows("/forget hello", "Forgot hello");
    snippets.shows("/snip hello", "Nothing is saved as hello");
}

#[test]
fn people_lists_ranks() {
    let mut people = Example::new("people");
    people.shows("/ops", "~fred &anna @dax @mira");
    let count = people.fixture.controller.members().len();
    people.shows("/people", &format!("{count} people: 1 ~, 1 &, 2 @"));
}

#[test]
fn the_web_scripts_read_real_answers() {
    let mut wiki = Example::with(
        "wiki",
        &[],
        Web(&[("/summary/Internet_Relay_Chat", 200, r#"{"title":"IRC","extract":"IRC is a\n chat system.","content_urls":{"desktop":{"page":"https://en.wikipedia.org/wiki/IRC"}}}"#)]),
    );
    wiki.shows("/wiki Internet Relay Chat", "IRC: IRC is a chat system.");
    wiki.shown("https://en.wikipedia.org/wiki/IRC");
    wiki.shows("/wiki Nothing here", "Wikipedia has no article named Nothing here");

    let mut define = Example::with(
        "define",
        &[],
        Web(&[("/en/channel", 200, r#"[{"meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"A course."}]},{"partOfSpeech":"verb","definitions":[{"definition":"To direct."}]}]}]"#)]),
    );
    define.shows("/define channel", "channel (noun): A course.");
    define.shown("channel (verb): To direct.");
    define.shows("/define asdf", "No meaning found for asdf");

    let mut money = Example::with(
        "money",
        &[],
        Web(&[("amount=10&from=USD&to=EUR", 200, r#"{"amount":10.0,"base":"USD","date":"2026-12-28","rates":{"EUR":9.3659}}"#)]),
    );
    money.shows("/money 10 usd eur", "10 USD = 9.3659 EUR (2026-12-28)");
    money.shows("/money 10 usd xxx", "One of those currencies");
    money.shows("/money ten usd eur", "Usage");

    let mut github = Example::with(
        "github",
        &[],
        Web(&[("/repos/a/b.c/issues/12", 200, r#"{"state":"open","title":"It breaks","user":{"login":"zoe"},"html_url":"https://github.com/a/b.c/issues/12"}"#)]),
    );
    github.shows("/issue a/b.c#12", "a/b.c#12 (open): It breaks, by zoe");
    github.shows("/issue a/b.c#13", "a/b.c#13 does not exist");
    github.shows("/issue a/../../user#1", "Usage");

    let mut news = Example::with(
        "news",
        &[],
        Web(&[("topstories", 200, "[7,8]"), ("item/7", 200, r#"{"title":"One","score":5,"id":7}"#), ("item/8", 200, r#"{"title":"Two","score":6,"id":8}"#)]),
    );
    news.shows("/news", "One (5 points) https://news.ycombinator.com/item?id=7");
    news.shown("Two (6 points)");

    let mut weather = Example::with("weather", &[], Web(&[("/S%C3%A3o%20Paulo?format=3", 200, "S\u{e3}o Paulo: +20\n")]));
    weather.shows("/weather S\u{e3}o Paulo", "S\u{e3}o Paulo: +20");

    let mut youtube = Example::with("youtube", &[], Web(&[("v%3DdQw4w9WgXcQ", 200, r#"{"title":"A song","author_name":"A band"}"#)]));
    for link in ["https://youtu.be/dQw4w9WgXcQ?t=1", "https://www.youtube.com/watch?a=b&v=dQw4w9WgXcQ"] {
        youtube.fixture.controller.submit(ComposerSurface::Conversation, "/clear");
        youtube.hears("bob", &format!("look: {link}"));
        youtube.shown("A song (A band)");
    }
}

#[test]
fn links_seen_and_stats_watch_the_channel() {
    let mut links = Example::new("links");
    links.shows("/links", "No links yet");
    links.hears("bob", "see https://a.example/x and http://b.example");
    links.hears("anna", "https://a.example/x");
    links.shows("/links", "bob: http://b.example");
    links.shown("anna: https://a.example/x");

    let mut seen = Example::new("seen");
    seen.hears("Bob", "hi");
    seen.shows("/seen anna", "Have not seen anna speak");
    seen.shows("/seen bob", "bob last spoke less than a minute ago");
    seen.fixture.clock.advance(Duration::from_secs(7300));
    seen.shows("/seen BOB", "BOB last spoke 2 hours ago");

    let mut stats = Example::new("stats");
    stats.shows("/top", "Nobody has written yet");
    for nick in ["bob", "anna", "bob"] {
        stats.hears(nick, "hi");
    }
    stats.shows("/top", "bob 2, anna 1");
}

#[test]
fn autoreply_answers_each_person_once_an_hour() {
    let mut autoreply = Example::new("autoreply");
    let nick = autoreply.fixture.controller.current_nick_for(OMARCHY);
    let message = format!(":bob!b@host PRIVMSG {nick} :hello?");
    autoreply.line(&message);
    autoreply.sends_nothing();
    autoreply.shows("/busy In a meeting", "Will answer: In a meeting");
    autoreply.line(&message);
    autoreply.sent("PRIVMSG bob :(automatic) In a meeting");
    autoreply.fixture.clear_frames(OMARCHY);
    autoreply.line(&message);
    autoreply.sends_nothing();
    autoreply.fixture.clock.advance(Duration::from_secs(3600));
    autoreply.line(&message);
    autoreply.sent("PRIVMSG bob :(automatic) In a meeting");
    autoreply.shows("/busy", "Stopped answering");
    autoreply.line(":zoe!z@host PRIVMSG fred :hello?");
    autoreply.sends_nothing();
}

#[test]
fn karma_quotes_and_faq_answer_the_channel() {
    let mut karma = Example::new("karma");
    karma.hears("bob", "anna++");
    karma.sent("PRIVMSG #omarchy :anna has 1");
    karma.hears("bob", "Bob++");
    karma.hears("bob", "c++ is fun");
    karma.sends_nothing();
    karma.hears("bob", "!karma ANNA");
    karma.sent("PRIVMSG #omarchy :ANNA has 1");
    karma.hears("bob", "anna--");
    karma.sent("PRIVMSG #omarchy :anna has 0");

    let mut quotes = Example::new("quotes");
    quotes.hears("zed", "!addquote not allowed");
    quotes.sends_nothing();
    quotes.hears("dax", "!quote");
    quotes.sent("PRIVMSG #omarchy :There is no such quote");
    quotes.hears("dax", "!addquote it works here");
    quotes.sent("PRIVMSG #omarchy :Added quote 1");
    quotes.hears("zed", "!quote 1");
    quotes.sent("PRIVMSG #omarchy :Quote 1: it works here");
    quotes.shows("/delquote 1", "Deleted quote 1");
    quotes.shows("/delquote 1", "Usage");

    let mut faq = Example::new("faq");
    faq.hears("bob", "!faq rules");
    faq.sent("PRIVMSG #omarchy :Be kind, and stay on topic.");
    faq.hears("bob", "!faq rules");
    faq.sends_nothing();
    faq.hears("bob", "!faq constructor");
    faq.sent("PRIVMSG #omarchy :Topics: rules, paste");
}

#[test]
fn poll_and_guess_play_in_the_channel() {
    let mut poll = Example::new("poll");
    poll.shows("/poll Lunch?", "Usage");
    poll.sends("/poll Lunch? | pizza | sushi", "PRIVMSG #omarchy :Poll: Lunch? 1 pizza, 2 sushi. Vote with !vote and the number");
    for (nick, vote) in [("bob", 1), ("bob", 2), ("anna", 2), ("dax", 9)] {
        poll.hears(nick, &format!("!vote {vote}"));
    }
    poll.sends("/endpoll", "PRIVMSG #omarchy :Result: Lunch? pizza 0, sushi 2");
    poll.shows("/endpoll", "No poll is running");

    let mut guess = Example::with("guess", &[("random(1, 100)", "42")], EngineThread);
    guess.hears("bob", "42");
    guess.sends("/guess", "PRIVMSG #omarchy :I have a number from 1 to 100. What is it?");
    guess.hears("bob", "50");
    guess.sent("PRIVMSG #omarchy :50 is too high");
    guess.hears("anna", "42");
    guess.sent("PRIVMSG #omarchy :anna got it in 2 tries. It was 42");
}

#[test]
fn greeter_and_auto_voice_meet_people() {
    let mut greeter = Example::new("greeter");
    greeter.line(":zed!z@host JOIN #omarchy");
    greeter.sent("PRIVMSG #omarchy :Welcome, zed");
    greeter.fixture.clear_frames(OMARCHY);
    greeter.line(":zoe!z@host JOIN #omarchy");
    greeter.sends_nothing();

    let mut voice = Example::new("auto-voice");
    voice.line(":zed!z@host JOIN #omarchy");
    voice.sent("MODE #omarchy +v zed");
    voice.fixture.clear_frames(OMARCHY);
    voice.line(":dax!d@host MODE #omarchy -q fred");
    voice.line(":zoe!z@host JOIN #omarchy");
    voice.sends_nothing();
}

#[test]
fn moderator_word_filter_and_tempban_keep_order() {
    let mut moderator = Example::new("moderator");
    moderator.line(":alice!a@host JOIN #omarchy");
    moderator.sent("MODE #omarchy +o alice");
    for _ in 0..6 {
        moderator.hears("zed", "spam");
    }
    moderator.sent("KICK #omarchy zed :flood (number 1 here)");
    moderator.fixture.clear_frames(OMARCHY);
    for _ in 0..6 {
        moderator.hears("dax", "ops may");
    }
    moderator.sends_nothing();
    moderator.picks("Give voice", "sol");
    moderator.sent("MODE #omarchy +v sol");
    moderator.picks("Kick with a reason", "sol");
    moderator.answers("too loud");
    moderator.sent("KICK #omarchy sol :too loud");

    let mut filter = Example::new("word-filter");
    filter.hears("dax", "badword");
    filter.hears("zed", "a badwordish word");
    filter.sends_nothing();
    filter.hears("zed", "a BadWord!");
    filter.sent("PRIVMSG #omarchy :zed, please mind your language");
    filter.hears("zed", "badword");
    filter.sent("KICK #omarchy zed :language");
    filter.hears("zed", "badword");
    filter.sent("MODE #omarchy +b zed!*@*");
    filter.sent("KICK #omarchy zed :language");

    let mut tempban = Example::with("tempban", &[("m: 60", "m: 1"), (">= 60", ">= 1")], EngineThread);
    tempban.sends("/tempban zed 1m take a break", "KICK #omarchy zed :take a break");
    tempban.sent("MODE #omarchy +b zed!*@*");
    tempban.sent("MODE #omarchy -b zed!*@*");
    tempban.shows("/tempban zed", "Usage");
}

#[test]
fn rejoin_gives_up_after_three_kicks() {
    let mut rejoin = Example::with("rejoin", &[("\"again\", 10,", "\"again\", 1,")], EngineThread);
    rejoin.line(":dax!d@host KICK #omarchy sol :bye");
    rejoin.sends_nothing();
    for _ in 0..3 {
        rejoin.fixture.clear_frames(OMARCHY);
        rejoin.line(":dax!d@host KICK #omarchy fred :bye");
        rejoin.sent("JOIN #omarchy");
        rejoin.line(":fred!f@host JOIN #omarchy");
    }
    rejoin.line(":dax!d@host KICK #omarchy fred :bye");
    rejoin.shown("Kicked again");
}

/// A new example needs a test here.
#[test]
fn every_example_is_tested() {
    let tests = include_str!("examplescripts.rs");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/scripts");
    let list = std::fs::read_to_string(folder.join("README.md")).unwrap();
    for entry in std::fs::read_dir(folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if let Some(name) = name.strip_suffix(".js") {
            assert!(tests.contains(&format!("Example::new(\"{name}\")")) || tests.contains(&format!("\"{name}\",")), "{name}");
            assert!(list.contains(&format!("({name}.js)")), "{name} is not in the list");
        }
    }
}

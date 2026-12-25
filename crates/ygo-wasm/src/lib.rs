//! The game for a web page. The page sends one JSON command at a time to
//! `Host::handle` and gets JSON back; everything the page shows comes from
//! the human's observation, so no hidden card ever reaches the browser.
//!
//! Commands (`cmd` names the variant):
//! - `init`: the data files as text; returns the decks and bots on offer,
//!   the deck rules and, for the deck builder, each card's copy limit and
//!   whether it goes in the Extra Deck.
//! - `check_deck`: a deck's JSON text; returns its name and every problem
//!   (cards, ban list, deck rules; not a collection). Decks built in the
//!   page join the duel by being passed to `init` with the shipped ones.
//! - `start`: deck and bot choices, a seed, who goes first, and optionally
//!   the human's earlier choices to replay (resuming a game); returns a view.
//! - `play`: the index of one of the offered actions; returns a view.
//!   `start` and `play` also return `steps`: after each move that did
//!   something the human can see (theirs, then the bot's), a view without
//!   log lines and its cues, for the page to animate one move at a time.
//! - `view`, `card` (a card's text by instance), `record` (JSON Lines).

mod view;
#[cfg(target_arch = "wasm32")]
mod wasm;

use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use ygo_data::{Banlist, Bundle, CardDb, Deck, Rules, TokenFile, check_deck};
use ygo_engine::{DeckList, Event, GameSetup, InstanceId, Observation, PlayerId};
use ygo_play::bots::Bots;
use ygo_play::decks;
use ygo_play::session::PlaySession;

/// The human is always player 0.
pub const HUMAN: PlayerId = PlayerId(0);

/// The data files the page loads, as text.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InitData {
    rules: String,
    cards: String,
    banlist: String,
    /// `tokens.json`, used when the rules name a Tokens file.
    tokens: String,
    /// Deck files: name (for errors and choosing) and JSON text.
    decks: Vec<DeckFile>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Init(InitData),
    Start {
        deck: String,
        bot_deck: String,
        bot: String,
        seed: u64,
        first: First,
        #[serde(default)]
        choices: Vec<usize>,
    },
    Play {
        index: usize,
    },
    View,
    Card {
        instance: u8,
    },
    Record,
    CheckDeck {
        text: String,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeckFile {
    file: String,
    text: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum First {
    Me,
    Bot,
    Random,
}

struct Loaded {
    bundle: Bundle,
    bots: Bots,
    /// Legal decks by file name.
    decks: Vec<(String, Deck)>,
}

/// Everything the page talks to: the loaded data and the game in play.
#[derive(Default)]
pub struct Host {
    /// The trained network the bots play with (`set_network`, before
    /// `init`).
    network: Option<ygo_ai::neural::Judge>,
    /// The search bot's own network (`set_search_network`, before `init`).
    search_network: Option<ygo_ai::neural::Judge>,
    loaded: Option<Loaded>,
    session: Option<PlaySession>,
    /// The human's choices so far, so the page can resume the game.
    choices: Vec<usize>,
    /// The observation behind each step of the last answer (for tests).
    step_observations: Vec<Observation>,
}

/// Plays the bot's moves one at a time after `first` (the events of the
/// human's move, if any); after each move with cues, a step: its view and
/// cues.
fn run_steps(
    session: &mut PlaySession,
    first: Option<Vec<Event>>,
    observations: &mut Vec<Observation>,
) -> Vec<Value> {
    observations.clear();
    let mut steps = Vec::new();
    let mut events = first.or_else(|| session.bot_step());
    while let Some(e) = events {
        let cues = view::cues(&e, HUMAN);
        if !cues.is_empty() {
            steps.push(json!({ "view": view::build(session, false), "cues": cues }));
            observations.push(session.observation());
        }
        events = session.bot_step();
    }
    steps
}

impl Host {
    /// Loads the trained network from the bytes of its file; the next
    /// `init` offers the `network` and `network-search` bots.
    pub fn set_network(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let net = ygo_ai::neural::Net::from_bytes(bytes, &ygo_ai::neural::cpu())?;
        self.network = Some(ygo_ai::neural::Judge::from(&net));
        Ok(())
    }

    /// Loads the search bot's network from the bytes of its file; without
    /// it `network-search` plays with the `set_network` one.
    pub fn set_search_network(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let net = ygo_ai::neural::Net::from_bytes(bytes, &ygo_ai::neural::cpu())?;
        self.search_network = Some(ygo_ai::neural::Judge::from(&net));
        Ok(())
    }

    /// Runs one JSON command; the answer is `{ "ok": ... }` or
    /// `{ "error": "..." }`.
    pub fn handle(&mut self, request: &str) -> String {
        let answer = serde_json::from_str::<Command>(request)
            .map_err(|e| format!("bad command: {e}"))
            .and_then(|c| self.run(c));
        match answer {
            Ok(v) => json!({ "ok": v }).to_string(),
            Err(e) => json!({ "error": e }).to_string(),
        }
    }

    fn run(&mut self, command: Command) -> Result<Value, String> {
        match command {
            Command::Init(data) => self.init(data),
            Command::Start {
                deck,
                bot_deck,
                bot,
                seed,
                first,
                choices,
            } => self.start(&deck, &bot_deck, &bot, seed, first, &choices),
            Command::Play { index } => {
                let session = self.session.as_mut().ok_or("no game in progress")?;
                let events = session
                    .play_human(index)
                    .ok_or_else(|| format!("action {index} is not offered"))?;
                self.choices.push(index);
                let steps = run_steps(session, Some(events), &mut self.step_observations);
                self.view(steps)
            }
            Command::View => self.view(Vec::new()),
            Command::Card { instance } => {
                let session = self.session.as_ref().ok_or("no game in progress")?;
                Ok(json!(session.card_text(InstanceId(instance))))
            }
            Command::CheckDeck { text } => {
                let loaded = self.loaded.as_ref().ok_or("data not loaded")?;
                let deck = Deck::parse(&text, Path::new("deck")).map_err(|e| e.to_string())?;
                let b = &loaded.bundle;
                let problems = check_deck(&deck, &b.cards, &b.banlist, &b.rules, None);
                let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
                Ok(json!({ "name": deck.name, "problems": problems }))
            }
            Command::Record => {
                let session = self.session.as_ref().ok_or("no game in progress")?;
                Ok(json!(session.record().to_jsonl()))
            }
        }
    }

    fn init(&mut self, data: InitData) -> Result<Value, String> {
        let err = |e: ygo_data::DataError| e.to_string();
        let rules = Rules::parse(&data.rules, Path::new("rules.toml")).map_err(err)?;
        let mut cards = CardDb::parse(&data.cards, Path::new("cards.json")).map_err(err)?;
        if rules.cards.tokens.is_some() {
            let file = TokenFile::parse(&data.tokens, Path::new("tokens.json")).map_err(err)?;
            cards = cards.with_tokens(file.tokens).map_err(err)?;
        }
        let banlist = Banlist::parse(&data.banlist, Path::new("banlist.json")).map_err(err)?;
        let bundle = Bundle::from_parts(rules, cards, banlist).map_err(err)?;
        let mut bots = Bots::new(&bundle);
        bots.network = self.network.clone();
        bots.search_network = self.search_network.clone();

        let mut offered = Vec::new();
        let mut legal = Vec::new();
        for f in data.decks {
            let path = Path::new(&f.file);
            let checked = Deck::parse(&f.text, path)
                .map_err(|e| e.to_string())
                .and_then(|d| decks::check_legal(d, path, &bundle).map_err(|e| e.to_string()));
            match checked {
                Ok(deck) => {
                    offered.push(json!({ "file": f.file, "name": deck.name, "legal": true }));
                    legal.push((f.file, deck));
                }
                Err(problem) => {
                    offered.push(json!({ "file": f.file, "legal": false, "problem": problem }))
                }
            }
        }
        // The first bot offered is the strongest.
        let names = bots.names();
        let rules = &bundle.rules.deck;
        let mut pool: Vec<Value> = bundle
            .cards
            .iter()
            .map(|c| {
                json!({
                    "id": c.id.0,
                    "limit": bundle.banlist.limit_for(c.id, rules.default_copy_limit),
                    "extra": c.card_type.is_extra_deck(),
                })
            })
            .collect();
        pool.sort_by_key(|c| c["id"].as_u64());
        let answer = json!({
            "decks": offered,
            "default_bot": names[0],
            "bots": names,
            "deck_rules": {
                "main_min": rules.main_min,
                "main_max": rules.main_max,
                "extra_max": rules.extra_max,
                "default_copy_limit": rules.default_copy_limit,
            },
            "pool": pool,
        });
        self.loaded = Some(Loaded {
            bundle,
            bots,
            decks: legal,
        });
        self.session = None;
        Ok(answer)
    }

    fn start(
        &mut self,
        deck: &str,
        bot_deck: &str,
        bot: &str,
        seed: u64,
        first: First,
        choices: &[usize],
    ) -> Result<Value, String> {
        let loaded = self.loaded.as_ref().ok_or("data not loaded")?;
        let find = |file: &str| {
            loaded
                .decks
                .iter()
                .find(|(f, _)| f == file)
                .map(|(_, d)| d)
                .ok_or_else(|| format!("no legal deck named {file}"))
        };
        let (mine, theirs) = (find(deck)?, find(bot_deck)?);
        let player = loaded.bots.make(bot, seed ^ 0xB0)?;
        let mut setup = GameSetup::new([DeckList::from(mine), DeckList::from(theirs)], seed);
        setup.first_player = match first {
            First::Me => Some(HUMAN),
            First::Bot => Some(HUMAN.opponent()),
            First::Random => None,
        };
        let mut session = PlaySession::new_waiting(
            loaded.bots.shared.clone(),
            loaded.bots.cards.clone(),
            &setup,
            HUMAN,
            player,
            bot,
        )
        .map_err(|e| e.to_string())?;
        // A new game animates the bot's opening moves; a resumed one is
        // shown as it stands.
        let steps = if choices.is_empty() {
            run_steps(&mut session, None, &mut self.step_observations)
        } else {
            self.step_observations.clear();
            session.run_bot();
            Vec::new()
        };
        for (n, &index) in choices.iter().enumerate() {
            if !session.play(index) {
                return Err(format!("saved choice {n} ({index}) no longer applies"));
            }
        }
        self.session = Some(session);
        self.choices = choices.to_vec();
        self.view(steps)
    }

    /// The game in progress, if any.
    pub fn session(&self) -> Option<&PlaySession> {
        self.session.as_ref()
    }

    /// The observation behind each step of the last `start` or `play`
    /// answer, in order (tests check each step shows only what it may).
    pub fn step_observations(&self) -> &[Observation] {
        &self.step_observations
    }

    fn view(&self, steps: Vec<Value>) -> Result<Value, String> {
        let session = self.session.as_ref().ok_or("no game in progress")?;
        Ok(json!({
            "view": view::build(session, true),
            "choices": self.choices,
            "steps": steps,
        }))
    }
}

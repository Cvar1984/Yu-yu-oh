//! `ygo`: quick access to everything.

use ygo_cli::{bots, build, decks, league, pick_deck, play, replay, sim, train, tui};

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ygo_data::{Bundle, Collection, DataError, Deck, check_deck};
use ygo_deckbuilder::build::Settings;
use ygo_deckbuilder::picks::pool::Pool;

/// A third of a search game went to the system's allocator.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(
    name = "ygo",
    version,
    about = "Yu-Gi-Oh! LOB/MRD/SRL engine, bot and deck builder"
)]
struct Cli {
    /// House rules file; it also names the card and ban list files.
    #[arg(long, global = true, default_value = "config/rules.toml")]
    rules: PathBuf,
    /// Directory that relative paths in the rules file resolve against.
    #[arg(long, global = true, default_value = ".")]
    data_root: PathBuf,
    /// The trained network the `network` bot plays with (and
    /// `network-search` when the search network's file is missing).
    #[arg(long, global = true, default_value = "data/networks/best.bpk")]
    network: PathBuf,
    /// The trained network the `network-search` bot plays with.
    #[arg(long, global = true, default_value = "data/networks/search.bpk")]
    search_network: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load the rules, card pool and ban list and print a summary.
    CheckData {
        /// Also load and validate this collection file.
        #[arg(long)]
        collection: Option<PathBuf>,
    },
    /// Check a deck against the card pool, ban list, rules and optionally a collection.
    CheckDeck {
        deck: PathBuf,
        /// Only allow cards and copies from this collection file.
        #[arg(long)]
        collection: Option<PathBuf>,
    },
    /// Play bot against bot and print win rates and speed.
    Sim {
        deck_a: PathBuf,
        deck_b: PathBuf,
        /// Player A: `network` (the shipped network), `network-search`, `random`, `neural:<checkpoint>` or `neural-search:<checkpoint>`.
        #[arg(long, default_value = "random")]
        bot_a: String,
        /// Player B: `network` (the shipped network), `network-search`, `random`, `neural:<checkpoint>` or `neural-search:<checkpoint>`.
        #[arg(long, default_value = "random")]
        bot_b: String,
        /// Number of games; each player goes first in half of them.
        #[arg(short = 'n', long, default_value_t = 100)]
        games: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// A game still running after this many turns is a draw.
        #[arg(long, default_value_t = ygo_engine::GameSetup::DEFAULT_MAX_TURNS)]
        max_turns: u32,
        /// Write every game's record (JSON Lines) into this directory.
        #[arg(long)]
        record: Option<PathBuf>,
        /// Games played at once; results do not depend on it.
        #[arg(long, default_value_t = 1)]
        threads: usize,
        #[command(flatten)]
        search: SearchArgs,
    },
    /// Train the neural bot to imitate the bots of recorded games
    /// (`ygo sim --record`): their choices and who won (M6 step 4).
    Imitate {
        /// Directories of game records (`*.jsonl`).
        #[arg(required = true)]
        records: Vec<PathBuf>,
        /// Where to save the trained network.
        #[arg(long)]
        out: PathBuf,
        /// Start from this network instead of a new one.
        #[arg(long)]
        from: Option<PathBuf>,
        /// A new network twice as wide (`Widths::WIDE`); ignored with --from.
        #[arg(long)]
        wide: bool,
        /// A new wide network that also learns a vector per card
        /// (`Widths::CARDS`, `docs/network-v2-plan.md`); ignored with --from.
        #[arg(long, conflicts_with = "wide")]
        cards: bool,
        /// Learn from players whose label starts with one of these
        /// (comma-separated); all but `random` when empty.
        #[arg(long, default_value = "")]
        teachers: String,
        #[arg(long, default_value_t = 3)]
        epochs: usize,
        #[arg(long, default_value_t = 128)]
        batch: usize,
        #[arg(long, default_value_t = 1e-3)]
        learning_rate: f64,
        /// One record in this many is held out to measure agreement.
        #[arg(long, default_value_t = 10)]
        holdout: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Where the network trains: `cpu`, or `cuda` or `cuda:<n>` in a
        /// build with `--features cuda`. Several share the work:
        /// `cuda:0,cuda:1`.
        #[arg(long = "device", default_value = "cpu", value_delimiter = ',', value_parser = ygo_ai::neural::device)]
        devices: Vec<ygo_ai::neural::Device>,
    },
    /// Self-play training (AlphaZero): the best network's search plays
    /// itself, a candidate learns from the games, and it replaces the best
    /// only if it beats it (the M6 gate).
    Train {
        /// Decks for the mirror games, each played equally often.
        #[arg(required = true)]
        decks: Vec<PathBuf>,
        /// Opponent decks: each game pairs one of the decks with one of
        /// these (each pair equally often) instead of a mirror.
        #[arg(long, num_args = 1..)]
        against: Vec<PathBuf>,
        /// The first N generations play under the Exodia bootstrap rule: the
        /// search never sends its own Exodia cards anywhere but the hand
        /// while it has another move (`docs/exodia-plan.md`).
        #[arg(long, default_value_t = 0)]
        keep_pieces: usize,
        /// Play and train each generation from the latest candidate instead
        /// of the best; the gate still decides `best.bpk`.
        #[arg(long)]
        keep_training: bool,
        /// Learn from the best player's own games, played without search,
        /// to move as it does: with --build the network learns to build
        /// decks and keeps its playing.
        #[arg(long, conflicts_with_all = ["keep_pieces", "hard_targets"])]
        keep_playing: bool,
        /// The network to start from [default: the --network file].
        #[arg(long)]
        from: Option<PathBuf>,
        /// Add a card table to the start network (`Widths::CARDS`; it
        /// changes nothing until trained) if it has none.
        #[arg(long)]
        add_cards: bool,
        /// Directory for `best.bpk` and each generation's `gen-<g>.bpk`.
        #[arg(long, default_value = "checkpoints/train")]
        out: PathBuf,
        #[arg(long, default_value_t = 5)]
        generations: usize,
        /// Self-play games per generation.
        #[arg(long, default_value_t = 800)]
        games: u32,
        /// Generations of games the candidate trains on.
        #[arg(long, default_value_t = 3)]
        buffer: usize,
        /// Turns in which moves are drawn by the search's visits.
        #[arg(long, default_value_t = 4)]
        explore_turns: u32,
        /// Learn the search's most visited move instead of its visit shares.
        #[arg(long)]
        hard_targets: bool,
        /// Games of candidate against best (the gate).
        #[arg(long, default_value_t = 2000)]
        gate_games: u32,
        /// Stop after this many gates in a row keep the best (0: run every
        /// generation).
        #[arg(long, default_value_t = 0)]
        patience: usize,
        /// Gate with search on both sides, at this many network evaluations
        /// per decision, instead of each network alone (slower).
        #[arg(long)]
        gate_iterations: Option<u32>,
        #[arg(long, default_value_t = 2)]
        epochs: usize,
        #[arg(long, default_value_t = 128)]
        batch: usize,
        #[arg(long, default_value_t = 3e-4)]
        learning_rate: f64,
        #[arg(long, default_value_t = 10)]
        holdout: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value_t = all_cores())]
        threads: usize,
        /// Where the candidate trains: `cpu`, or `cuda` or `cuda:<n>` in a
        /// build with `--features cuda`. Several share the work:
        /// `cuda:0,cuda:1`. Self-play and the gate stay on the CPU
        /// (--threads).
        #[arg(long = "device", default_value = "cpu", value_delimiter = ',', value_parser = ygo_ai::neural::device)]
        devices: Vec<ygo_ai::neural::Device>,
        /// Also learn to build decks: this many new ones are tried per
        /// generation (20 is a good start), from every card within the ban
        /// list, scored against the --against decks, else data/decks.
        #[arg(long, default_value_t = 0)]
        build: usize,
        /// Games against each of those decks, per deck tried.
        #[arg(long, default_value_t = 20)]
        build_games: u32,
        /// Go on with the run in --out: its best.bpk, player.bpk and decks.
        /// Self-play games are not kept, so the first generations train on
        /// fewer.
        #[arg(long, conflicts_with = "from")]
        resume: bool,
        #[command(flatten)]
        search: SearchArgs,
    },
    /// Write legal decks for training: random decks from the whole pool
    /// under the ban list, or with `--from` mutants of the given decks
    /// (each `--swaps` Main Deck cards changed), taken in turn, or with
    /// `--core` decks the --network one fills around random cards.
    GenDecks {
        /// Directory for the decks, `<name>-<n>.json`.
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 20)]
        count: usize,
        /// Make mutants of these decks instead of random decks.
        #[arg(long, num_args = 1..)]
        from: Vec<PathBuf>,
        /// Main Deck cards each mutant changes.
        #[arg(long, default_value_t = 10)]
        swaps: usize,
        /// Start each deck from this many random cards, every copy the ban
        /// list allows, and let the --network one pick the rest.
        #[arg(long, conflicts_with_all = ["from", "size", "extra"])]
        core: Option<usize>,
        /// Main Deck size of a random deck.
        #[arg(long, default_value_t = 40)]
        size: usize,
        /// Extra Deck cards of a random deck.
        #[arg(long, default_value_t = 5)]
        extra: usize,
        /// File and deck name prefix [default: `random`, or the --from
        /// deck's file name].
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    /// Moves a network's learned card vectors to the current card pool
    /// after cards were added or removed: each card keeps its own vector,
    /// a new card starts with zeros. A network without vectors is copied.
    RemapNetwork {
        /// The `cards.json` the network was trained with.
        #[arg(long)]
        old_cards: PathBuf,
        /// The network to remap.
        #[arg(long)]
        from: PathBuf,
        /// Where to save the remapped network.
        #[arg(long)]
        out: PathBuf,
    },
    /// The league (M7): decks played by the network, rated generation after
    /// generation; the weakest leave, mutants of the best come in.
    League {
        #[command(subcommand)]
        action: LeagueCommand,
    },
    /// The deck builder (M8): searches each style for a stronger deck, a
    /// swap kept only when games on fresh seeds show it is better; resumes
    /// a stopped run. With --report, writes the built decks and reports.
    BuildDeck {
        /// The run's state; a Markdown log is written beside it.
        #[arg(long, default_value = "build/m8.json")]
        state: PathBuf,
        /// Play only these styles (by name, e.g. "E1 Toon"); all when left out.
        #[arg(long = "style")]
        styles: Vec<String>,
        /// Play until each chosen style has this many rounds.
        #[arg(long, default_value_t = 20)]
        rounds: usize,
        /// Stop between rounds once this many minutes have passed.
        #[arg(long)]
        max_minutes: Option<f64>,
        /// Write the built decks and their reports here instead of playing.
        #[arg(long)]
        report: Option<PathBuf>,
        /// Report games per style, against the gauntlet and head to head.
        #[arg(long, default_value_t = 2000)]
        report_games: u32,
        /// The bot both decks of every game play with.
        #[arg(long, default_value = "network")]
        bot: String,
        /// Games played at once; results do not depend on it.
        #[arg(long, default_value_t = 4)]
        threads: usize,
        /// A game still running after this many turns is a draw.
        #[arg(long, default_value_t = ygo_engine::GameSetup::DEFAULT_MAX_TURNS)]
        max_turns: u32,
        /// For a new run: the styles file (relative to --data-root).
        #[arg(long = "styles-file", default_value = "data/styles.json")]
        styles_file: PathBuf,
        /// The decks directory (relative to --data-root): the gauntlet and
        /// each style's fixed deck.
        #[arg(long, default_value = "data/decks")]
        decks: PathBuf,
        /// The run's seed (fixed for the run).
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Candidates a round.
        #[arg(long, default_value_t = Settings::default().candidates)]
        candidates: usize,
        /// Each candidate swaps 1 to this many cards.
        #[arg(long, default_value_t = Settings::default().max_swaps)]
        max_swaps: usize,
        /// Games per gauntlet deck in the race's first stage.
        #[arg(long, default_value_t = Settings::default().race[0])]
        race_games: u32,
        /// Games per gauntlet deck in the race's second stage.
        #[arg(long, default_value_t = Settings::default().race[1])]
        final_games: u32,
        /// Candidates in the race's second stage.
        #[arg(long, default_value_t = Settings::default().finalists)]
        finalists: usize,
        /// Games per gauntlet deck in one look of the confirmation.
        #[arg(long, default_value_t = Settings::default().look_games)]
        look_games: u32,
        /// Looks of the confirmation.
        #[arg(long, default_value_t = Settings::default().looks)]
        looks: usize,
        /// The bound of each look.
        #[arg(long, default_value_t = Settings::default().z)]
        z: f64,
    },
    /// Build a deck with the network: it fills several one card
    /// at a time, forecasts each, and the one that does best in matches is
    /// measured again on new games and saved.
    PickDeck {
        /// The network that picks the cards; the --network one plays the
        /// matches.
        #[arg(long, default_value = "data/networks/builder.bpk")]
        picker: PathBuf,
        /// Use only the cards and copies of this collection file [default:
        /// every card, within the ban list].
        #[arg(long)]
        collection: Option<PathBuf>,
        /// Whose deck it is, for the deck file.
        #[arg(long = "for", default_value = "owner")]
        played_by: String,
        /// Where to save the deck.
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "Built by the network")]
        name: String,
        /// Decks to measure it against [default: every deck in data/decks].
        #[arg(long, num_args = 1..)]
        against: Vec<PathBuf>,
        /// Decks built: the network's own choice, then varied ones.
        #[arg(long, default_value_t = 8)]
        tries: usize,
        /// How much the varied decks vary; 0 repeats the first.
        #[arg(long, default_value_t = 1.0)]
        temperature: f32,
        /// Games against each opponent, per deck built; the saved deck is
        /// measured on five times as many new ones.
        #[arg(long, default_value_t = 100)]
        games: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value_t = all_cores())]
        threads: usize,
    },
    /// Play against a bot in a full-screen terminal UI.
    Play {
        /// Your deck.
        #[arg(long)]
        deck: PathBuf,
        /// The bot's deck; defaults to a copy of yours.
        #[arg(long)]
        bot_deck: Option<PathBuf>,
        /// The opponent: `network` (the trained network, the default),
        /// `network-search`, `random`, or any bot name `ygo sim` takes.
        #[arg(long, default_value = "network")]
        bot: String,
        /// Shuffle seed; taken from the clock when left out.
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long, value_enum, default_value_t = play::First::Random)]
        first: play::First,
        /// A game still running after this many turns is a draw.
        #[arg(long, default_value_t = ygo_engine::GameSetup::DEFAULT_MAX_TURNS)]
        max_turns: u32,
        /// Record file; defaults to records/human/<time>-<seed>.jsonl.
        #[arg(long)]
        record: Option<PathBuf>,
        #[command(flatten)]
        search: SearchArgs,
    },
    /// Step through a recorded game in a full-screen terminal UI.
    Replay {
        /// A record written by `ygo play` or `ygo sim --record`.
        record: PathBuf,
        /// Whose cards are shown: one player's view, or everything.
        #[arg(long, value_enum, default_value_t = replay::View::All)]
        view: replay::View,
        /// Start at this turn.
        #[arg(long, default_value_t = 1)]
        turn: u32,
    },
}

/// How hard search bots (`network-search`, `neural-search:`) think.
#[derive(Subcommand)]
enum LeagueCommand {
    /// Start a league file, or resume it, and run more generations.
    Run {
        /// The league file; a Markdown log is written beside it.
        #[arg(long, default_value = "league/main.json")]
        league: PathBuf,
        /// Generations to run now.
        #[arg(long, default_value_t = 1)]
        generations: u32,
        /// The bot both decks of every game play with.
        #[arg(long, default_value = "network")]
        bot: String,
        /// Games played at once; results do not depend on it.
        #[arg(long, default_value_t = 4)]
        threads: usize,
        /// A game still running after this many turns is a draw.
        #[arg(long, default_value_t = ygo_engine::GameSetup::DEFAULT_MAX_TURNS)]
        max_turns: u32,
        /// For a new league: the shipped decks (fixed members).
        #[arg(long, default_value = "data/decks")]
        decks: PathBuf,
        /// For a new league: games each pair plays.
        #[arg(long, default_value_t = 20)]
        games: u32,
        /// For a new league: living population agents [default: two per
        /// shipped deck].
        #[arg(long)]
        population: Option<usize>,
        /// For a new league: living population agents each lineage keeps;
        /// each one that leaves is replaced by a mutant of its own lineage
        /// (0: mutants of the four best lineages, the M7 rule).
        #[arg(long, default_value_t = 1)]
        lineage_quota: usize,
        /// For a new league: its seed.
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    /// Show the ratings table.
    Table {
        #[arg(long, default_value = "league/main.json")]
        league: PathBuf,
        /// Write the best non-fixed decks into this directory.
        #[arg(long)]
        export: Option<PathBuf>,
        /// How many decks `--export` writes.
        #[arg(long, default_value_t = 5)]
        top: usize,
    },
}

#[derive(clap::Args)]
struct SearchArgs {
    /// Network evaluations per decision [default: 100, or no limit with
    /// --think].
    #[arg(long)]
    iterations: Option<u32>,
    /// Seconds a search bot thinks per decision (less if --iterations runs
    /// out first).
    #[arg(long)]
    think: Option<f64>,
    /// Weight of the network's prior against the average value (PUCT).
    #[arg(long, default_value_t = ygo_ai::mcts::MctsSettings::default().exploration)]
    exploration: f64,
}

impl SearchArgs {
    fn apply(&self, bots: &mut bots::Bots) -> Result<(), String> {
        let m = &mut bots.mcts;
        m.exploration = self.exploration;
        m.iterations = match (self.iterations, self.think) {
            (Some(n), _) => n,
            (None, Some(_)) => u32::MAX,
            (None, None) => m.iterations,
        };
        if let Some(secs) = self.think {
            let limit = std::time::Duration::try_from_secs_f64(secs)
                .map_err(|_| format!("--think {secs}: not a number of seconds"))?;
            m.time_limit = Some(limit);
        }
        Ok(())
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("error: {err}");
            let mut source = err.source();
            while let Some(s) = source {
                eprintln!("  caused by: {s}");
                source = s.source();
            }
            ExitCode::from(2)
        }
    }
}

/// `Ok(true)` when the checked data or deck is clean, `Ok(false)` when problems
/// were printed, `Err` when a file could not be loaded.
fn run(cli: Cli) -> Result<bool, Box<dyn std::error::Error>> {
    let bundle = Bundle::load(&cli.rules, &cli.data_root)?;
    match cli.command {
        Command::CheckData { collection } => {
            println!("rules:   {}", cli.rules.display());
            println!("cards:   {} loaded", bundle.cards.len());
            for (kind, count) in bundle.cards.count_by_kind() {
                println!("  {count:>4} {kind}");
            }
            println!("banlist: {} limited cards", bundle.banlist.limits.len());
            if let Some(path) = collection {
                let c = load_collection(&path, &bundle)?;
                println!(
                    "collection: {} cards, {} copies",
                    c.unique_cards(),
                    c.total_copies()
                );
            }
            Ok(true)
        }
        Command::CheckDeck { deck, collection } => {
            let deck = Deck::load(&deck)?;
            let collection = collection
                .map(|path| load_collection(&path, &bundle))
                .transpose()?;
            let problems = check_deck(
                &deck,
                &bundle.cards,
                &bundle.banlist,
                &bundle.rules,
                collection.as_ref(),
            );
            println!(
                "{}: {} main, {} extra",
                deck.name,
                deck.main_size(),
                deck.extra_size()
            );
            if problems.is_empty() {
                println!("legal");
                return Ok(true);
            }
            for p in &problems {
                println!("  - {p}");
            }
            println!("{} problem(s)", problems.len());
            Ok(false)
        }
        Command::Sim {
            deck_a,
            deck_b,
            bot_a,
            bot_b,
            games,
            seed,
            max_turns,
            record,
            threads,
            search,
        } => {
            if let Some(dir) = &record {
                std::fs::create_dir_all(dir).map_err(|source| DataError::Io {
                    path: dir.clone(),
                    source,
                })?;
            }
            let mut bots = bots::Bots::new(&bundle);
            load_network(&mut bots, &cli.network, &cli.search_network)?;
            search.apply(&mut bots)?;
            let deck_a = decks::load_legal(&deck_a, &bundle)?;
            let deck_b = decks::load_legal(&deck_b, &bundle)?;
            sim::run(
                &bots,
                &sim::SimOptions {
                    deck_a: &deck_a,
                    deck_b: &deck_b,
                    bot_a: &bot_a,
                    bot_b: &bot_b,
                    games,
                    seed,
                    max_turns,
                    record_dir: record.as_deref(),
                    threads,
                },
            )?;
            Ok(true)
        }
        Command::GenDecks {
            out,
            count,
            from,
            swaps,
            core,
            size,
            extra,
            name,
            seed,
        } => {
            use rand_chacha::ChaCha8Rng;
            use rand_core::SeedableRng;
            use ygo_deckbuilder::picks::build::build_around;
            use ygo_deckbuilder::slots::{mutate, random_deck};
            let parents = from
                .iter()
                .map(|d| decks::load_legal(d, &bundle))
                .collect::<Result<Vec<_>, _>>()?;
            let stem = |i: usize| match (&name, from.get(i % from.len().max(1))) {
                (Some(n), _) => n.clone(),
                (None, Some(path)) => path.file_stem().unwrap().to_string_lossy().into_owned(),
                (None, None) => "random".to_string(),
            };
            std::fs::create_dir_all(&out)?;
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let mut picker = match core {
                Some(_) => {
                    let net = ygo_ai::neural::Net::load(&cli.network, &ygo_ai::neural::cpu())?;
                    let shared = bots::Bots::new(&bundle).shared.clone();
                    let pool = ygo_deckbuilder::picks::pool::Pool::new(&bundle, shared, None);
                    Some((ygo_ai::neural::Judge::from(&net), pool))
                }
                None => None,
            };
            for i in 0..count {
                let label = format!("{}-{i:03}", stem(i));
                // A draw can fail the deck check; the next one from the same
                // generator is tried, so the run stays seeded.
                let deck = (0..100).find_map(|_| {
                    if let (Some(core), Some((judge, pool))) = (core, &mut picker) {
                        let main = build_around(judge, pool, core, &mut rng).ok()?;
                        return Some(pool.deck(&label, Some("enemy"), &main));
                    }
                    match parents.get(i % parents.len().max(1)) {
                        Some(p) => mutate(p, label.clone(), &bundle, None, swaps, &mut rng),
                        None => random_deck(label.clone(), &bundle, size, extra, &mut rng),
                    }
                });
                let deck = deck.ok_or_else(|| format!("{label}: no legal deck in 100 draws"))?;
                let path = out.join(format!("{label}.json"));
                std::fs::write(&path, serde_json::to_string_pretty(&deck)? + "\n")?;
            }
            println!("{count} decks written to {}", out.display());
            Ok(true)
        }
        Command::RemapNetwork {
            old_cards,
            from,
            out,
        } => {
            remap_network(&bundle, &old_cards, &from, &out)?;
            Ok(true)
        }
        Command::League { action } => match action {
            LeagueCommand::Run {
                league: path,
                generations,
                bot,
                threads,
                max_turns,
                decks,
                games,
                population,
                lineage_quota,
                seed,
            } => {
                let mut bots = bots::Bots::new(&bundle);
                load_network(&mut bots, &cli.network, &cli.search_network)?;
                let arena = league::BotArena {
                    bots: &bots,
                    bot: &bot,
                    threads,
                    max_turns,
                };
                let settings = ygo_train::league::Settings {
                    games,
                    population: population.unwrap_or(0),
                    lineage_quota,
                    ..Default::default()
                };
                league::run(
                    &arena,
                    &bundle,
                    league::RunOptions {
                        league: path,
                        player: league::player_id(&bot, &cli.network, &cli.search_network)?,
                        generations,
                        settings,
                        seed,
                        decks,
                    },
                )?;
                Ok(true)
            }
            LeagueCommand::Table {
                league: path,
                export,
                top,
            } => {
                league::table(&path, export.as_deref(), top)?;
                Ok(true)
            }
        },
        Command::BuildDeck {
            state,
            styles,
            rounds,
            max_minutes,
            report,
            report_games,
            bot,
            threads,
            max_turns,
            styles_file,
            decks,
            seed,
            candidates,
            max_swaps,
            race_games,
            final_games,
            finalists,
            look_games,
            looks,
            z,
        } => {
            // Data paths are relative to --data-root, like those in rules.toml.
            let (styles_file, decks) = (cli.data_root.join(styles_file), cli.data_root.join(decks));
            let mut bots = bots::Bots::new(&bundle);
            load_network(&mut bots, &cli.network, &cli.search_network)?;
            let arena = league::BotArena {
                bots: &bots,
                bot: &bot,
                threads,
                max_turns,
            };
            if let Some(out) = report {
                build::report(
                    &arena,
                    &bundle,
                    &bots.shared,
                    build::ReportOptions {
                        state,
                        out,
                        only: styles,
                        decks,
                        games: report_games,
                    },
                )?;
                return Ok(true);
            }
            let settings = Settings {
                candidates,
                max_swaps,
                race: [race_games, final_games],
                finalists,
                look_games,
                looks,
                z,
            };
            build::run(
                &arena,
                &bundle,
                build::RunOptions {
                    state,
                    player: league::player_id(&bot, &cli.network, &cli.search_network)?,
                    styles: styles_file,
                    decks,
                    only: styles,
                    rounds,
                    max_minutes,
                    seed,
                    settings,
                },
            )?;
            Ok(true)
        }
        Command::PickDeck {
            picker,
            collection,
            played_by,
            out,
            name,
            against,
            tries,
            temperature,
            games,
            seed,
            threads,
        } => {
            let bots = bots::Bots::new(&bundle);
            let load = |path: &Path| ygo_ai::neural::Net::load(path, &ygo_ai::neural::cpu());
            let (picker, player) = (load(&picker)?, load(&cli.network)?);
            let owned = collection
                .map(|path| load_collection(&path, &bundle))
                .transpose()?;
            let opponents = if against.is_empty() {
                pick_deck::opponents(&cli.data_root.join("data/decks"), &bundle)?
            } else {
                against
                    .iter()
                    .map(|d| decks::load_legal(d, &bundle))
                    .collect::<Result<Vec<_>, _>>()?
            };
            pick_deck::run(
                &bundle,
                bots.shared.clone(),
                &picker,
                &ygo_ai::neural::Judge::from(&player),
                &pick_deck::BuildOptions {
                    collection: owned.as_ref(),
                    played_by: &played_by,
                    out: &out,
                    name: &name,
                    opponents: &opponents,
                    tries,
                    temperature,
                    games,
                    seed,
                    threads,
                },
            )?;
            Ok(true)
        }
        Command::Imitate {
            records,
            out,
            from,
            wide,
            cards,
            teachers,
            epochs,
            batch,
            learning_rate,
            holdout,
            seed,
            devices,
        } => {
            imitate(
                &bundle,
                &records,
                &out,
                from.as_deref(),
                match (wide, cards) {
                    (_, true) => ygo_ai::neural::Widths::CARDS,
                    (true, _) => ygo_ai::neural::Widths::WIDE,
                    _ => ygo_ai::neural::Widths::BASE,
                },
                &teachers,
                &ygo_train::imitation::Options {
                    epochs,
                    batch,
                    learning_rate,
                    holdout,
                    seed,
                    devices,
                    ..Default::default()
                },
            )?;
            Ok(true)
        }
        Command::Train {
            decks: deck_files,
            against,
            keep_pieces,
            keep_training,
            keep_playing,
            from,
            add_cards,
            out,
            generations,
            games,
            buffer,
            explore_turns,
            hard_targets,
            gate_games,
            patience,
            gate_iterations,
            epochs,
            batch,
            learning_rate,
            holdout,
            seed,
            threads,
            devices,
            build,
            build_games,
            resume,
            search,
        } => {
            let mut bots = bots::Bots::new(&bundle);
            search.apply(&mut bots)?;
            let load = |files: &[PathBuf]| {
                files
                    .iter()
                    .map(|d| decks::load_legal(d, &bundle))
                    .collect::<Result<Vec<_>, _>>()
            };
            let (decks, against) = (load(&deck_files)?, load(&against)?);
            let from = match resume {
                true => out.join("best.bpk"),
                false => from.unwrap_or_else(|| cli.network.clone()),
            };
            let cpu = ygo_ai::neural::cpu();
            let mut start = ygo_ai::neural::Net::load(&from, &cpu)?;
            if add_cards {
                start = start.with_card_table(&cpu, ygo_ai::neural::Widths::CARDS.cards);
            }
            let player = match resume {
                true => ygo_ai::neural::Net::load(&out.join("player.bpk"), &cpu)?,
                false => start.clone(),
            };
            let opponents = match against.is_empty() {
                true => pick_deck::opponents(&cli.data_root.join("data/decks"), &bundle)?,
                false => against.clone(),
            };
            let mut first = decks.clone();
            if resume {
                for path in train::saved_decks(&out) {
                    first.push(decks::load_legal(&path, &bundle)?);
                }
            }
            let building = (build > 0).then(|| {
                let pool = Pool::new(&bundle, bots.shared.clone(), None);
                train::Building {
                    proposals: build,
                    games: build_games,
                    ..train::Building::new(pool, &opponents, &first)
                }
            });
            train::run(
                &bots,
                start,
                player,
                resume,
                &train::TrainOptions {
                    decks: &decks,
                    against: &against,
                    keep_pieces,
                    keep_training,
                    keep_playing,
                    out: &out,
                    generations,
                    games,
                    buffer,
                    explore_turns,
                    hard_targets,
                    gate_games,
                    patience,
                    gate_search: gate_iterations.map(|iterations| ygo_ai::mcts::MctsSettings {
                        iterations,
                        ..bots.mcts.clone()
                    }),
                    search: bots.mcts.clone(),
                    train: ygo_train::imitation::Options {
                        epochs,
                        batch,
                        learning_rate,
                        holdout,
                        seed,
                        devices,
                        ..Default::default()
                    },
                    seed,
                    threads,
                    building,
                },
            )?;
            Ok(true)
        }
        Command::Play {
            deck,
            bot_deck,
            bot,
            seed,
            first,
            max_turns,
            record,
            search,
        } => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let seed = seed.unwrap_or(now.as_nanos() as u64);
            let mut bots = bots::Bots::new(&bundle);
            load_network(&mut bots, &cli.network, &cli.search_network)?;
            search.apply(&mut bots)?;
            let deck = decks::load_legal(&deck, &bundle)?;
            let bot_deck = bot_deck
                .map(|p| decks::load_legal(&p, &bundle))
                .transpose()?;
            let session = play::start(
                &bots,
                &play::PlayOptions {
                    deck: &deck,
                    bot_deck: bot_deck.as_ref(),
                    bot: &bot,
                    seed,
                    first,
                    max_turns,
                },
            )?;
            let path = record.unwrap_or_else(|| play::default_record_path(seed, now.as_secs()));
            let mut app = tui::App::new(session);
            let shown = tui::run(&mut app);
            play::save_record(&app.session, &path)?;
            shown?;
            println!("record saved to {}", path.display());
            Ok(true)
        }
        Command::Replay { record, view, turn } => {
            let text = std::fs::read_to_string(&record).map_err(|source| DataError::Io {
                path: record.clone(),
                source,
            })?;
            let parsed = ygo_engine::GameRecord::from_jsonl(&text)?;
            let shared =
                ygo_engine::Shared::new(bundle.rules.clone(), &bundle.cards, ygo_cards::registry());
            let mut session = replay::ReplaySession::new(&shared, parsed, view)?;
            session.jump_to_turn(turn);
            tui::run(&mut replay::ReplayApp {
                session,
                quit: false,
            })?;
            Ok(true)
        }
    }
}

/// The processor's cores: as many threads as can run at once.
fn all_cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

/// The shipped networks, when their files exist; the `network` bots refuse
/// to play without the first, and `network-search` falls back to it
/// without the second.
fn load_network(bots: &mut bots::Bots, path: &Path, search: &Path) -> Result<(), String> {
    let load = |p: &Path| -> Result<_, String> {
        Ok(p.exists()
            .then(|| ygo_ai::neural::Net::load(p, &ygo_ai::neural::cpu()))
            .transpose()?
            .map(|net| ygo_ai::neural::Judge::from(&net)))
    };
    bots.network = load(path)?;
    bots.search_network = load(search)?;
    Ok(())
}

fn load_collection(path: &Path, bundle: &Bundle) -> Result<Collection, DataError> {
    let collection = Collection::load(path)?;
    collection.validate(&bundle.cards)?;
    Ok(collection)
}

/// `ygo imitate`: reads the records, trains, saves the network.
/// `ygo remap-network`: card rows follow each card's id from the old pool
/// (the old cards with today's Tokens) to the current one.
fn remap_network(
    bundle: &ygo_data::Bundle,
    old_cards: &Path,
    from: &Path,
    out: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::collections::HashMap;
    use ygo_ai::encode::CARD_ROWS;
    use ygo_ai::neural::{Net, cpu};
    use ygo_engine::{CardIndex, CardPool};
    let tokens = bundle.cards.tokens().cloned().collect();
    let old = CardPool::from_db(&ygo_data::CardDb::load(old_cards)?.with_tokens(tokens)?);
    let new = CardPool::from_db(&bundle.cards);
    if new.len() >= CARD_ROWS {
        return Err(format!("{} cards do not fit {CARD_ROWS} rows", new.len()).into());
    }
    let ids = |pool: &CardPool| -> Vec<ygo_data::CardId> {
        (0..pool.len() as u16)
            .map(|i| pool.get(CardIndex(i)).id)
            .collect()
    };
    let old_rows: HashMap<_, usize> = ids(&old)
        .into_iter()
        .enumerate()
        .map(|(i, id)| (id, i + 1))
        .collect();
    // Row 0 is a hidden card; a card's row is its pool index plus 1.
    let mut rows = vec![Some(0)];
    rows.extend(ids(&new).iter().map(|id| old_rows.get(id).copied()));
    let added: Vec<String> = (0..new.len() as u16)
        .map(|i| new.get(CardIndex(i)))
        .filter(|c| !old_rows.contains_key(&c.id))
        .map(|c| c.name.clone())
        .collect();
    let removed = old_rows.len() + added.len() - new.len();
    let moved = rows
        .iter()
        .enumerate()
        .filter(|&(r, s)| s.is_some_and(|o| o != r))
        .count();
    Net::load(from, &cpu())?.remap_card_rows(&rows).save(out)?;
    println!(
        "{} cards: {moved} moved, {removed} removed, new: {}",
        new.len(),
        if added.is_empty() {
            "none".to_string()
        } else {
            added.join(", ")
        }
    );
    println!("saved {}", out.display());
    Ok(())
}

fn imitate(
    bundle: &ygo_data::Bundle,
    dirs: &[PathBuf],
    out: &std::path::Path,
    from: Option<&std::path::Path>,
    widths: ygo_ai::neural::Widths,
    teachers: &str,
    opts: &ygo_train::imitation::Options,
) -> Result<(), Box<dyn std::error::Error>> {
    use ygo_ai::neural::{Net, cpu};
    let mut records = Vec::new();
    for dir in dirs {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        files.sort();
        for f in files {
            let text = std::fs::read_to_string(&f)?;
            records.push(
                ygo_engine::GameRecord::from_jsonl(&text)
                    .map_err(|e| format!("{}: {e}", f.display()))?,
            );
        }
    }
    let prefixes: Vec<&str> = teachers.split(',').filter(|t| !t.is_empty()).collect();
    let teacher = |label: &str| {
        if prefixes.is_empty() {
            label != "random"
        } else {
            prefixes.iter().any(|p| label.starts_with(p))
        }
    };
    let shared =
        ygo_engine::Shared::new(bundle.rules.clone(), &bundle.cards, ygo_cards::registry());
    let net = match from {
        Some(path) => Net::load(path, &cpu())?,
        None => Net::with_widths(&cpu(), widths),
    };
    println!(
        "{} records from {} directories, training on {:?}",
        records.len(),
        dirs.len(),
        opts.devices
    );
    let net = ygo_train::imitation::train(net, &records, &shared, &teacher, opts, &mut |e| {
        println!(
            "epoch {}: {} samples, loss {:.3}, held-out agreement {:.1}% and value error {:.3} ({} decisions), {:.0}s",
            e.epoch,
            e.samples,
            e.loss,
            100.0 * e.agreement,
            e.value_error,
            e.held_out,
            e.seconds
        );
    })?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    net.save(out)?;
    println!("saved {}", out.display());
    Ok(())
}

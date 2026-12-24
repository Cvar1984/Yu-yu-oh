//! What a card does, read from its text, as `MEANING_F` numbers.
//!
//! The script features of `encode` say how an effect starts, not what it
//! does: to them Pot of Greed, Raigeki and Hinotama are one card. Here the
//! modern card text is cut into conditions ("When an attack is
//! declared:") and clauses ("draw 2 cards"), and phrases in them become
//! numbers: what is done and to whose cards, how much damage, Life Points,
//! ATK and DEF, when it starts, how long it lasts, which Types and
//! Attributes it names. The text decides, never the card's name or id, so
//! a new card needs nothing here (handoff: cards are features).
//!
//! It is a reader of phrases, not of rules: a rough picture the network
//! learns to use, the same for the same text.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::encode::{ATTRIBUTES, RACES};

/// What a clause does, to the viewer of the text ("you"), the opponent, or
/// either side. The value is how many cards: a fifth each, 1 for "all".
const ACTS: [&str; 21] = [
    "draw",
    "discard",
    "send from Deck",
    "search",
    "recover",
    "special summon",
    "tribute",
    "destroy monster",
    "destroy spell/trap",
    "destroy card",
    "banish",
    "return to hand",
    "return to deck",
    "take control",
    "change position",
    "negate",
    "look",
    "cannot attack",
    "skip",
    "cannot use",
    "retarget",
];
const SIDES: [&str; 3] = ["you", "opponent", "either"];

/// Sizes, each scaled to stay near 0 to 1.
const AMOUNTS: [&str; 17] = [
    "damage to you",
    "damage to opponent",
    "damage to either",
    "you gain LP",
    "opponent gains LP",
    "either gains LP",
    "you lose LP",
    "either loses LP",
    "pay LP",
    "ATK change",
    "DEF change",
    "ATK at most",
    "ATK at least",
    "DEF at most",
    "Level at most",
    "Level at least",
    "Level named",
];

/// Phrases looked for in the conditions: when the effect may start.
const WHEN: [(&str, &[&str]); 25] = [
    ("flip", &["|flip|"]),
    ("standby", &["standby phase"]),
    ("end phase", &["end phase"]),
    ("battle phase", &["battle phase"]),
    ("main phase", &["main phase"]),
    (
        "opponent's turn",
        &["opp's turn", "opp's standby", "opp's battle", "opp's next"],
    ),
    (
        "each turn",
        &["each player's", "respective turns", "each of"],
    ),
    ("once per turn", &["once per turn"]),
    (
        "attack",
        &["declares an attack", "attacks", "attacked", "attacking"],
    ),
    ("battle damage", &["battle damage"]),
    ("damage taken", &["take damage"]),
    (
        "destroyed by battle",
        &[
            "destroyed by battle",
            "result of battle",
            "destroyed a monster",
        ],
    ),
    ("to the GY", &["to the gy", "to your gy"]),
    ("summon", &["summoned", "summons"]),
    (
        "spell activated",
        &[
            "spell card is activated",
            "activates a spell",
            "spell/trap card is activated",
            "field spell card is",
            "continuous spell card is",
        ],
    ),
    (
        "trap activated",
        &[
            "trap card is activated",
            "spell/trap card is activated",
            "continuous trap card is",
        ],
    ),
    ("targets one monster", &["exactly 1 monster"]),
    ("draws or discards", &["draws", "draw a card", "discard"]),
    (
        "control or position changes",
        &["control of", "changed from", "position card is changed"],
    ),
    ("own spell destroyed", &["of your spell"]),
    ("own trap destroyed", &["of your trap", "destroy a trap"]),
    ("own monster returned", &["of your monsters"]),
    (
        "by the opponent's effect",
        &["controlled by opp", "opp's effect"],
    ),
    ("opponent controls", &["opp controls"]),
    (
        "a card is on the field",
        &["is on the field", "while you control", "is equipped"],
    ),
];

/// Phrases looked for in the whole text: scope, objects and limits.
const HOW: [(&str, &[&str]); 49] = [
    ("targets", &["target"]),
    ("all", &["all ", "as many"]),
    ("random", &["random"]),
    ("for each", &["for each", "each time", "for every"]),
    ("up to", &["up to", "any number"]),
    ("coin", &["coin"]),
    ("half", &["half", "halved"]),
    ("double", &["double"]),
    ("non-", &["non-", "a non "]),
    ("face-up", &["face-up"]),
    ("face-down", &["face-down", " set "]),
    ("Attack Position", &["a-position"]),
    ("Defense Position", &["d-position"]),
    ("monster", &["monster"]),
    ("spell", &["spell"]),
    ("trap", &["trap"]),
    ("field spell", &["field spell"]),
    ("equip", &["equip"]),
    ("continuous", &["continuous"]),
    (
        "effect monster",
        &["effect monster", "flip effect", "flip monster"],
    ),
    ("ritual monster", &["ritual monster"]),
    ("ritual spell", &["ritual spell"]),
    ("ritual summon", &["ritual summon"]),
    ("fusion", &["fusion"]),
    ("tokens", &["token"]),
    ("hand", &["hand"]),
    ("deck", &["deck"]),
    ("top of deck", &["top "]),
    ("GY", &["gy"]),
    (
        "until the end of the turn",
        &[
            "until the end",
            "this turn",
            "the turn this",
            "the same turn",
        ],
    ),
    (
        "next turn",
        &[
            "next turn",
            "your next",
            "opp's next",
            "following turn",
            "2nd turn",
            "3rd turn",
            "4th",
        ],
    ),
    (
        "stays",
        &[
            "while this card",
            "as long as",
            "remains",
            "each time",
            "each of",
        ],
    ),
    ("destroys itself", &[]),
    ("ATK to zero", &["atk 0 during"]),
    (
        "either GY",
        &["either gy", "any gy", "their own gy", "their gy"],
    ),
    (
        "no normal summon",
        &["cannot be normal summoned", "only be special summoned"],
    ),
    (
        "direct attack",
        &["attack opp directly", "opp's lp directly"],
    ),
    ("piercing", &["piercing"]),
    ("extra attack", &["second attack", "battle phase twice"]),
    ("no battle damage", &["no battle damage"]),
    ("not destroyed", &["cannot be destroyed"]),
    ("unaffected", &["unaffected"]),
    ("draws until", &["draw until", "same number"]),
    (
        "declare",
        &["declare 1", "declaring", "2 monster card attributes"],
    ),
    ("type becomes", &["become", "treated as"]),
    ("original ATK", &["original atk", "switch the original"]),
    ("reversed", &["reversed"]),
    ("normal summon", &["normal summon", "normal set"]),
    ("zone", &["zone"]),
];

const ACT_F: usize = ACTS.len() * SIDES.len();

/// Numbers per card text.
pub const MEANING_F: usize =
    ACT_F + AMOUNTS.len() + WHEN.len() + HOW.len() + RACES.len() + ATTRIBUTES.len();

/// The name of number `i`, for tests and for reading what a card became.
pub fn name(i: usize) -> String {
    let mut i = i;
    if i < ACT_F {
        return format!("{}: {}", ACTS[i / SIDES.len()], SIDES[i % SIDES.len()]);
    }
    i -= ACT_F;
    for block in [
        &AMOUNTS[..],
        &WHEN.map(|w| w.0)[..],
        &HOW.map(|h| h.0)[..],
        &RACES[..],
        &ATTRIBUTES[..],
    ] {
        if i < block.len() {
            return block[i].to_string();
        }
        i -= block.len();
    }
    panic!("a number past MEANING_F");
}

/// Appends the numbers of `text` to `out`. Each text is read once per
/// thread and remembered.
pub fn push(text: &str, out: &mut Vec<f32>) {
    thread_local! {
        static READ: RefCell<HashMap<String, Box<[f32]>>> = RefCell::new(HashMap::new());
    }
    READ.with_borrow_mut(|read| {
        if !read.contains_key(text) {
            read.insert(text.to_string(), meaning(text).into_boxed_slice());
        }
        out.extend_from_slice(&read[text]);
    });
}

/// The numbers of `text`, `MEANING_F` of them.
pub fn meaning(text: &str) -> Vec<f32> {
    let text = plain(text);
    let mut m = Meaning {
        out: vec![0.0; MEANING_F],
        object: Object::Card,
        side: EITHER,
        count: ONE,
        subject: YOU,
        from_gy: false,
        itself: false,
    };
    let mut conditions = String::from("|");
    for sentence in sentences(&text) {
        let (when, clauses) = split(sentence);
        for w in when {
            conditions.push_str(w);
            conditions.push('|');
            m.condition(w);
        }
        // Who acts carries over inside a sentence ("your opponent discards
        // 1 card, and discard 1 more"), or when the next one points back.
        if !["those", "that", "them", "excavated"]
            .iter()
            .any(|w| word(sentence, w))
        {
            m.subject = YOU;
        }
        for c in clauses {
            m.clause(c);
        }
    }
    let has = |t: &str, words: &[&str]| words.iter().any(|w| t.contains(w));
    let start = ACT_F + AMOUNTS.len();
    for (i, (_, words)) in WHEN.iter().enumerate() {
        m.out[start + i] = f32::from(has(&conditions, words));
    }
    let start = start + WHEN.len();
    for (i, (_, words)) in HOW.iter().enumerate() {
        m.out[start + i] = f32::from(has(&text, words));
        if words.is_empty() {
            m.out[start + i] = f32::from(m.itself);
        }
    }
    m.out
}

/// One card, as a count.
const ONE: f32 = 0.2;

const YOU: usize = 0;
const OPPONENT: usize = 1;
const EITHER: usize = 2;

#[derive(Clone, Copy, PartialEq)]
enum Object {
    Monster,
    SpellTrap,
    Card,
}

/// Lower case, one wording for each thing, no card names, no asides.
fn plain(text: &str) -> String {
    let mut s = String::with_capacity(text.len());
    // Card names stand in quotation marks; what they name is not a word of
    // the effect ("Trap Master", "Time Wizard").
    let mut quoted = false;
    // Asides explain the rules; "(from your hand)" is part of the effect.
    let mut aside = 0;
    let lower = text.to_lowercase().replace("(s)", "s");
    let lower = lower.replace("(from your hand)", "from your hand");
    for c in lower.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                if quoted && aside == 0 {
                    s.push_str("named");
                }
            }
            '(' => aside += 1,
            ')' => aside -= 1,
            _ if quoted || aside > 0 => {}
            c if c.is_whitespace() => s.push(' '),
            c => s.push(c),
        }
    }
    for (from, to) in [
        ("  ", " "),
        ("graveyard", "gy"),
        ("life points", "lp"),
        ("points of ", ""),
        (" points", ""),
        ("-type", ""),
        ("atk and def", "atk/def"),
        ("atk or def", "atk/def"),
        ("attack position", "a-position"),
        ("defense position", "d-position"),
        ("side of the field", "field"),
        ("his/her", "their"),
        ("remove from play", "banish"),
        (
            "remove the selected cards from play",
            "banish the selected cards",
        ),
        ("remove it from play", "banish it"),
        ("removed from play", "banished"),
        ("select and see", "look at"),
        ("pick up and see", "look at"),
        ("see the top", "look at the top"),
        ("select", "target"),
        ("choose", "target"),
        ("offer", "tribute"),
        ("you can only activate this card", "activate only"),
        ("you can only activate this effect", "activate only"),
        ("you can activate this card", "activate only"),
        ("this card can only be activated", "activate only"),
        ("you can ", ""),
        ("your opponent", "opp"),
        ("an opponent", "opp"),
        ("the opponent", "opp"),
        ("opponent", "opp"),
        ("monster cards", "monsters"),
        ("monster card", "monster"),
        ("a card effect opp controls", "an effect controlled by opp"),
    ] {
        s = s.replace(from, to);
    }
    s
}

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split(['.', '●'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// How a condition begins, and how one begins inside a clause.
const CONDITION: [&str; 13] = [
    "when ",
    "if ",
    "each time ",
    "while ",
    "during ",
    "as long as ",
    "at the ",
    "after ",
    "once per turn",
    "until ",
    "activate only",
    "for each",
    "even ",
];
const TAIL: [&str; 6] = [
    " each time ",
    " when ",
    " if ",
    " while ",
    " during ",
    " at each ",
];
const JOINTS: [&str; 13] = [
    "; ",
    ", also",
    ", then",
    ", and if you do",
    ", otherwise",
    " and decrease",
    " and lose",
    " and inflict",
    " to destroy",
    " and draw",
    " and add",
    " and special summon",
    ", and special summon",
];

/// The conditions and the clauses of a sentence.
fn split(sentence: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut when, mut clauses) = (Vec::new(), Vec::new());
    let mut rest = sentence;
    // Everything before a colon is a condition, except a cost.
    while let Some((head, tail)) = rest.split_once(": ") {
        when.push(head);
        rest = tail;
    }
    loop {
        rest = rest.trim_start_matches([' ', ',', ';']);
        if !CONDITION.iter().any(|c| rest.starts_with(c)) {
            break;
        }
        // "Activate only when ..." is one to its end.
        let whole = rest.starts_with("activate only");
        match rest.split_once(", ").filter(|_| !whole) {
            Some((head, tail)) => {
                when.push(head);
                rest = tail;
            }
            None => {
                when.push(rest);
                rest = "";
            }
        }
    }
    let mut parts = vec![rest];
    for joint in JOINTS {
        parts = parts
            .into_iter()
            .flat_map(|p| {
                // Keep the verb of " and lose" with what follows it.
                let mut cut = Vec::new();
                let mut p = p;
                while let Some(at) = p.find(joint) {
                    cut.push(&p[..at]);
                    let skip = if joint.starts_with(" and ") {
                        5
                    } else if joint.starts_with(" to ") {
                        4
                    } else {
                        joint.len()
                    };
                    p = &p[at + skip..];
                }
                cut.push(p);
                cut
            })
            .collect();
    }
    for p in parts {
        let p = p.trim_matches([' ', ',', ';']);
        let at = TAIL.iter().filter_map(|t| p.find(t)).min();
        let (clause, tail) = at.map_or((p, ""), |at| p.split_at(at));
        if !tail.is_empty() {
            when.push(tail);
        }
        if !clause.is_empty() {
            clauses.push(clause);
        }
    }
    (when, clauses)
}

/// The number at the start of `s`, after any spaces.
fn leading(s: &str) -> Option<f32> {
    let s = s.trim_start();
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    s[..end].parse().ok()
}

/// The first number in `s` of 100 or more: Life Points, ATK, DEF.
fn size(s: &str) -> Option<f32> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter_map(|w| w.parse::<f32>().ok())
        .find(|n| *n >= 100.0)
}

/// The first number in `s` that counts cards: not a Level, not "3 times",
/// not "at least 2".
fn how_many(s: &str) -> Option<f32> {
    let words: Vec<&str> = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().enumerate().find_map(|(i, w)| {
        let before = if i > 0 { words[i - 1] } else { "" };
        let other = ["level", "equal", "least", "is"].contains(&before)
            || words.get(i + 1) == Some(&"times");
        w.parse::<f32>().ok().filter(|n| *n < 100.0 && !other)
    })
}

fn word(s: &str, w: &str) -> bool {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|x| x == w)
}

/// Reads a text clause by clause.
struct Meaning {
    out: Vec<f32>,
    /// What the text last spoke of, for "destroy it".
    object: Object,
    side: usize,
    count: f32,
    /// Who acts in this sentence.
    subject: usize,
    /// The cards spoken of are in a Graveyard.
    from_gy: bool,
    /// The card destroys itself.
    itself: bool,
}

impl Meaning {
    /// Whose cards `s` speaks of, if it says.
    fn side_of(s: &str) -> Option<usize> {
        let both = [
            "both players",
            "each player",
            "either",
            "you and opp",
            "you or opp",
            "their respective",
            "any gy",
        ];
        if both.iter().any(|w| s.contains(w)) {
            Some(EITHER)
        } else if s.contains("opp's") || s.contains("opp controls") {
            Some(OPPONENT)
        } else if s.contains("on the field") {
            Some(EITHER)
        } else if word(s, "opp") {
            Some(OPPONENT)
        } else if word(s, "you") || word(s, "your") {
            Some(YOU)
        } else {
            None
        }
    }

    /// Which cards `s` speaks of, if it says.
    fn object_of(s: &str) -> Option<Object> {
        let monster = s.contains("monster");
        let spell_trap =
            s.contains("spell") || s.contains("trap") || !monster && s.contains("equip card");
        match (monster, spell_trap) {
            (true, true) => Some(Object::Card),
            (true, false) => Some(Object::Monster),
            (false, true) => Some(Object::SpellTrap),
            (false, false) => (word(s, "card") || word(s, "cards")).then_some(Object::Card),
        }
    }

    /// A condition names what the effect then acts on ("When your
    /// opponent's monster attacks: destroy that monster"), and limits.
    fn condition(&mut self, s: &str) {
        let time = ["during", "at the", "until", "once", "after"]
            .iter()
            .any(|w| s.trim_start().starts_with(w));
        if !time {
            self.object = Self::object_of(s).unwrap_or(self.object);
            self.side = Self::side_of(s).unwrap_or(self.side);
            self.count = ONE;
        }
        self.limits(s);
    }

    fn act(&mut self, name: &str, side: usize, value: f32) {
        let a = ACTS.iter().position(|x| *x == name).expect("a known act");
        let slot = &mut self.out[a * SIDES.len() + side];
        *slot = slot.max(value);
    }

    fn amount(&mut self, name: &str, value: f32) {
        let a = AMOUNTS
            .iter()
            .position(|x| *x == name)
            .expect("a known amount");
        let slot = &mut self.out[ACT_F + a];
        // The larger of two (Umi raises some ATK and lowers others).
        if value.abs() > slot.abs() {
            *slot = value;
        }
    }

    /// Who does what `s` says, if it says: "opp draws", not "damage to
    /// opp" or "monsters opp controls".
    fn subject_of(s: &str) -> Option<usize> {
        if ["both players", "each player", "you and opp", "turn player"]
            .iter()
            .any(|w| s.contains(w))
        {
            return Some(EITHER);
        }
        let words: Vec<&str> = s.split([' ', ',']).filter(|w| !w.is_empty()).collect();
        for (i, w) in words.iter().enumerate() {
            let before = if i > 0 { words[i - 1] } else { "" };
            let after = words.get(i + 1).copied().unwrap_or("");
            match *w {
                "opp" if !["to", "by"].contains(&before) && !after.starts_with("control") => {
                    return Some(OPPONENT);
                }
                "they" if !after.starts_with("control") => return Some(OPPONENT),
                "you" if !after.starts_with("control") => return Some(YOU),
                _ => {}
            }
        }
        word(s, "your").then_some(YOU)
    }

    fn clause(&mut self, s: &str) {
        let has = |w: &str| s.contains(w);
        let is = |words: &[&str]| words.iter().any(|w| word(s, w));
        // What is paid says nothing about what the effect acts on.
        let paid = word(s, "lp") && has("pay")
            || ["discard ", "tribute "].iter().any(|w| s.starts_with(w)) && !has("target");
        let before = (self.object, self.side, self.count, self.from_gy);
        // "destroy it", "that target": what was spoken of before.
        let points_back = is(&["it", "that", "those", "them", "they"])
            || ["the cards", "the selected", "the target", "the monster"]
                .iter()
                .any(|w| s.contains(w));
        let object = Self::object_of(s);
        self.object = match object {
            Some(Object::Card) if points_back => before.0,
            Some(o) => o,
            None => before.0,
        };
        self.side = match Self::side_of(s) {
            // "that target to your hand": yours is where it goes.
            Some(YOU) if points_back && has("to your") => before.1,
            Some(side) => side,
            None if points_back => before.1,
            None => EITHER,
        };
        self.count = if has("all ") || has("as many") || has("entire") {
            1.0
        } else {
            match how_many(s) {
                Some(n) => (n / 5.0).min(1.0),
                None if points_back => before.2,
                None => ONE,
            }
        };
        if has("deck") {
            self.from_gy = has("in your gy");
        } else if has("in your gy") || has("either gy") || has("their own gy") {
            self.from_gy = true;
        }
        if let Some(who) = Self::subject_of(s) {
            self.subject = who;
        }
        let (side, subject, count) = (self.side, self.subject, self.count);
        // How many cards follow a verb: "draw 3 cards", "discard 1 card".
        let after = |verb: &str| {
            let rest = s.find(verb).map_or("", |at| &s[at + verb.len()..]);
            let rest = rest.split_once(' ').map_or("", |(_, r)| r);
            match leading(rest) {
                Some(n) if n < 100.0 => (n / 5.0).min(1.0),
                _ if rest.starts_with("a ") || rest.starts_with("this ") => ONE,
                _ => count,
            }
        };
        self.kinds(s);
        self.numbers(s, subject);
        self.limits(s);

        if is(&["draw", "draws"]) && !has("draw phase") {
            self.act("draw", subject, after("draw"));
        }
        if is(&["discard", "discards"]) {
            // "Look at your opponent's hand, select 1 card in it and discard"
            let whose = if has("in it") { OPPONENT } else { subject };
            self.act("discard", whose, after("discard"));
        }
        if has("top of their deck to the gy") || has("remaining cards to the gy") {
            self.act("send from Deck", subject, count);
        }
        if word(s, "add") && has("hand") {
            let what = if self.from_gy { "recover" } else { "search" };
            self.act(what, subject, after("add"));
        }
        if is(&["summon", "summons"]) && has("special summon") && !has("cannot") {
            self.act("special summon", subject, after("special summon"));
        }
        if has("is special summoned") {
            self.act("special summon", side, count);
        }
        if has("take control") || has("switch control") {
            self.act("take control", OPPONENT, count);
        }
        if is(&["tribute", "tributes", "tributing"]) && !has("cannot") && !has("tribute summon") {
            self.act("tribute", subject, after("tribut"));
        }
        if has("destroy this card") || has("this card is destroyed") || has("must destroy it") {
            self.itself = true;
        } else if (is(&["destroy", "destroys"])
            || has("is destroyed")
            || has("are destroyed")
            || has("will be destroyed"))
            && !has("cannot")
        {
            let what = match self.object {
                Object::Monster => "destroy monster",
                Object::SpellTrap => "destroy spell/trap",
                Object::Card => "destroy card",
            };
            // "2 of your monsters and 1 of your opponent's monsters"
            if side == OPPONENT && has("of your ") {
                self.act(what, YOU, count);
                self.act(what, OPPONENT, ONE);
            } else {
                self.act(what, side, count);
            }
        }
        if has("banish") {
            self.act("banish", side, count);
        }
        if has("return") && (has("hand") || has("deck")) {
            let to = if has("deck") {
                "return to deck"
            } else {
                "return to hand"
            };
            self.act(to, side, count);
        }
        if has("shuffle") && has("into") || has("place") && has("top of") || has("bottom of") {
            self.act("return to deck", side, count);
        }
        let position = has("a-position") || has("d-position") || has("battle position");
        if !has("cannot") && (position && has("change") || word(s, "flip") && has("face-up")) {
            self.act("change position", side, count);
        }
        if has("negate") {
            self.act("negate", side, count);
        }
        if has("look at") || has("reveal") || has("show") {
            let whose = if subject == EITHER {
                EITHER
            } else if word(s, "opp") && !has("to opp") {
                OPPONENT
            } else {
                subject
            };
            self.act("look", whose, after("look at"));
        }
        if has("cannot attack") || has("cannot declare") || has("can only attack") {
            self.act("cannot attack", side, 1.0);
        }
        if has("skip") || has("phase for that turn ends") {
            self.act("skip", side, 1.0);
        }
        let barred = [
            "cannot play",
            "cannot be used",
            "cannot be activated",
            "cannot be set",
            "cannot use",
            "can use the",
            "cannot be tributed",
            "cannot summon",
            "cannot conduct",
        ];
        if barred.iter().any(|w| has(w)) {
            self.act("cannot use", side, 1.0);
        }
        if has("now targets") || has("another correct target") {
            self.act("retarget", side, 1.0);
        }
        if paid {
            (self.object, self.side, self.count, self.from_gy) = before;
        }
    }

    /// The Types and Attributes a clause names: 1, or -1 when it weakens
    /// them (Umi: Fish up, Machine down).
    fn kinds(&mut self, s: &str) {
        let sign = if s.contains("lose") || s.contains("decrease") {
            -1.0
        } else {
            1.0
        };
        let start = MEANING_F - RACES.len() - ATTRIBUTES.len();
        // The longest names first: "Beast-Warrior" is not Beast or Warrior.
        let mut left = s.to_string();
        let mut names: Vec<(usize, String)> = RACES
            .iter()
            .chain(&ATTRIBUTES)
            .map(|n| n.to_lowercase())
            .enumerate()
            .collect();
        names.sort_by_key(|(_, n)| std::cmp::Reverse(n.len()));
        for (i, n) in names {
            let found = left.match_indices(&n).any(|(at, _)| {
                let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
                let tail = left[at + n.len()..].trim_start_matches('s').chars().next();
                edge(left[..at].chars().next_back()) && edge(tail)
            });
            if found {
                self.out[start + i] = sign;
                left = left.replace(&n, "#");
            }
        }
    }

    /// Damage, Life Points, ATK, DEF and Levels.
    fn numbers(&mut self, s: &str, subject: usize) {
        let has = |w: &str| s.contains(w);
        let size_of = size(s);
        // Each "<n> damage to <whom>" by itself (Tremendous Fire has two).
        let mut from = 0;
        for (at, _) in s.match_indices("damage") {
            let head = &s[from..at];
            from = at + "damage".len();
            if head.ends_with("battle ") || !(has("inflict") || has("take")) {
                continue;
            }
            let tail = s[from..].split("damage").next().unwrap_or("");
            let whom = if word(tail, "opp") || word(tail, "them") {
                "damage to opponent"
            } else if word(tail, "your") || has("take") && subject == YOU {
                "damage to you"
            } else {
                "damage to either"
            };
            // No number: damage equal to something's ATK.
            self.amount(whom, size(head).unwrap_or(1000.0) / 2000.0);
        }
        let more = has("gain") || has("increase");
        let less = has("lose") || has("decrease");
        if word(s, "lp") && has("pay") || has("cost of") {
            self.amount("pay LP", size_of.unwrap_or(4000.0) / 2000.0);
        } else if word(s, "lp") && more && !has("damage") {
            let whose = ["you gain LP", "opponent gains LP", "either gains LP"][subject];
            self.amount(whose, size_of.unwrap_or(2000.0) / 2000.0);
        } else if word(s, "lp") && less {
            let whose = if word(s, "you") || word(s, "your") {
                "you lose LP"
            } else {
                "either loses LP"
            };
            self.amount(whose, size_of.unwrap_or(4000.0) / 5000.0);
        } else if more || less {
            let change = size_of.unwrap_or(500.0) / 1000.0 * if less { -1.0 } else { 1.0 };
            let both = has("atk/def");
            if both || word(s, "atk") {
                self.amount("ATK change", change);
            }
            if both || word(s, "def") && !word(s, "atk") {
                self.amount("DEF change", change);
            }
        }
    }

    /// "1500 or less ATK", "with an ATK of 500 or less", "Level 4 or lower".
    fn limits(&mut self, s: &str) {
        let has = |w: &str| s.contains(w);
        if let Some(n) = size(s).filter(|_| !word(s, "lp")) {
            let def = word(s, "def") && !word(s, "atk");
            if has("or less") {
                self.amount(if def { "DEF at most" } else { "ATK at most" }, n / 2000.0);
            } else if has("or more") {
                self.amount("ATK at least", n / 2000.0);
            }
        }
        if let Some(at) = s.find("level") {
            let level = s[at..]
                .split(|c: char| !c.is_ascii_digit())
                .find_map(|w| w.parse::<f32>().ok())
                .unwrap_or(1.0);
            let what = if has("or lower") || has("or less") {
                "Level at most"
            } else if has("or higher") || has("or more") {
                "Level at least"
            } else {
                "Level named"
            };
            self.amount(what, level / 12.0);
        }
    }
}

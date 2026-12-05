# Network v2 plan: a network that knows each card

Status (2026-12-05): owner's answers below; step 1 done (`aa872ef`, the
decision and its alternatives in `docs/adr/0001-network-card-identity.md`);
step 2 under way.

## Owner's answers (2026-12-05)

- Goal: a network good at playing, understanding and choosing cards: both
  the choices inside a duel and building decks (M8, the deck builder, which
  uses this network to judge decks).
- The network gets a learned vector per card (a new network; the shipped
  one is replaced only past the M6 gate).
- Training runs here, on this container's 4 CPU cores.

## Why

The network reads a card only through its features (kind, subtype, Level,
ATK/DEF, Attribute, Type, effect kinds, speed, hooks, tags, place,
position), never which card it is (`ygo-ai/src/encode.rs`). Measured
2026-12-05 (each Main Deck card encoded in the viewer's Deck): the 509 Main
Deck cards give only 370 distinct encodings, and **162 cards share an
encoding with another card**, in 23 groups. The largest: 32 Normal Spells
look the same (Raigeki, Dark Hole, Pot of Greed, Graceful Charity, Painful
Choice, Card Destruction, Heavy Storm, Polymerization, Upstart Goblin...);
18 Normal Traps (Mirror Force, Waboku, Jar of Greed, Magical Hats, Ceasefire...);
17 targeting Normal Traps (Trap Hole, Dust Tornado, Backup Soldier...); 18
Equips; 13 Field Spells; 10 targeting Spells (Change of Heart, Monster
Reborn, Nobleman of Crossout, De-Spell...). The network can only tell them
apart from what happens after they are played. This is the "understanding
cards" gap.

Two more lessons from the runs so far:
- The value head is the weak part (value error 0.76 to 0.98 on a scale where
  always guessing 0 gives 1.0).
- Training on a narrow set of games forgets the rest: the Exodia run
  (`docs/exodia-plan.md`) learned Exodia but fell to 47.4% ±1.9 in the
  other decks' mirrors.

## Steps

1. **Card identity in the network.** `encode` also gives each card vector
   its card's row (the card's index in the engine's pool plus 1; 0 for a
   hidden card, whose identity the viewer does not know) and each action
   the rows of its subject, its first target and its first cost. The
   network holds a learned table of 1,024 rows by 32 (rows past the pool
   are never used; row 0 learns "unknown"), and adds a projection of the
   row's vector to the first card layer and to the action layer. Features
   stay, so similar cards still share what they have in common. Old files
   (no table) still load and play as before. The rows follow the engine's
   pool (the cards and the Token sorted by id): a card added to or removed
   from the data moves the rows after it, so it needs a new network (or a
   remap of the table), and a test pins the order. Tests: encode gives
   every visible card its row and hidden cards 0, never a hidden card's id
   (a sample that looks the same gives the same rows); two cards with one
   encoding now differ; a file round-trips.
2. **Bootstrap.** The new network learns the shipped network's play: games
   of the shipped network on both sides, every deck against every deck
   (the 12 shipped decks, 144 pairs, mirrors included), recorded, then
   `ygo imitate --cards` from scratch (a new `Widths::CARDS` network). Measured: agreement with the
   shipped network on held-out decisions, value error, and the new network
   alone against the shipped one alone (expected about even).
3. **Broad self-play.** `ygo train --from` the bootstrap, every deck
   against every deck (`--against` with all 12, so nothing is forgotten),
   the Exodia rule for the first 2 generations (it acts only on a player
   whose Deck holds Exodia), the M6 recipe otherwise, in runs of 6
   generations here (about 5 hours each). After each run: the run's best
   against the shipped network, both alone, fresh seeds, every deck's
   mirror and every pairing; it replaces `data/networks/best.bpk` only if
   the 95% interval lies above 50% overall **and** in the mirrors of the
   non-Exodia decks (the owner's rule from the Exodia run). Also with
   search on both sides, and the Exodia deck's numbers as before.
4. **Choosing cards: M8, the deck builder**, with its own plan
   (`docs/m8-plan.md`) once a network has shipped from step 3; its gate is
   the owner's (2026-11-29): in a league, the builder's best deck of each
   style ranks above that style's fixed deck.

Each step is committed with its numbers here; a step that does not help is
reported as such before the next starts.

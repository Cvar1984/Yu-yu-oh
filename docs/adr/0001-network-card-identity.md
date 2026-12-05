# ADR-0001: The network learns a vector per card

**Status:** Accepted and confirmed (2026-12-05): the card-table network
passed the owner's shipping rule and is the shipped network
**Date:** 2026-12-05
**Deciders:** the owner (answer of 2026-12-05: "Yes, new network")
**Plan:** `docs/network-v2-plan.md`, step 1

## Context

The owner wants a network that is good at playing, understanding and
choosing cards: duel choices now, deck building (M8) next.

The network (`ygo-ai/src/neural.rs`) reads each card only through its
features from `encode.rs`: kind, subtype, Level, ATK/DEF, Attribute, Type,
effect-kind counts, speed, hooks, tags, place and position. It never sees
which card it is. Measured on 2026-12-05 (each Main Deck card encoded in the
viewer's Deck), the 509 Main Deck cards give only 370 distinct encodings, and
162 cards share an encoding with another card, in 23 groups:

| Group | Cards | Examples |
| --- | --- | --- |
| Normal Spells | 32 | Raigeki, Dark Hole, Pot of Greed, Graceful Charity, Card Destruction |
| Normal Traps | 18 | Mirror Force, Waboku, Jar of Greed, Magical Hats |
| Equip Spells | 18 | |
| Targeting Normal Traps | 17 | Trap Hole, Dust Tornado |
| Field Spells | 13 | |
| Targeting Spells | 10 | Change of Heart, Monster Reborn, Nobleman of Crossout |

The network can tell these cards apart only by what happens after they are
played. Judging a card in the hand or in a decklist is the core of M8, so
this gap matters most there.

These constraints held:
- The engine stays free of AI concerns and does no I/O. Cards are keyed by
  id. Nothing about rules is hard-coded.
- No hidden card may reach the network. Bots see only their observation,
  and `PlayerView::sample` redeals hidden cards.
- The shipped wide network (`data/networks/best.bpk`, 4,118,020 bytes) must
  keep loading in the CLI and the browser. It is replaced only past the M6
  gate.
- Training runs on this container's 4 CPU cores (owner).
- KISS: no new dependency and no data files that need hand upkeep.

## Decision

Each card vector in `Encoded` carries a card row: the card's index in the
engine's pool plus 1, or 0 when the viewer cannot see the card. Each action
carries the rows of its card, its first target and its first cost. A new
widths variant, `Widths::CARDS` (the wide network plus a table), holds a
learned table of 1,024 rows by 32 numbers. Projections of a row's vector are
added to the first card layer and to the action layer. Features stay, so
similar cards still share what they have in common and the table only learns
what the features miss. The table is an `Option`, so base and wide files load
unchanged. burn refuses both missing and extra tensors, so the loader still
finds each file's widths.

Cost: 66,048 more parameters (table 32,768; card projection 8,448; action
projection 24,832), about 264 KB, or 6% of the wide file.

## Options considered

### A. A learned card table on top of the features (chosen)

| Dimension | Assessment |
| --- | --- |
| Complexity | Low: one optional module, two row lists in `Encoded`, about 270 lines with tests |
| Cost | +6% parameters; one table lookup per card per decision |
| Generalisation | Features carry over to similar cards; the table needs games with a card before its row is worth anything |
| Upkeep | None by hand; the rows depend on the pool's order (see Consequences) |

**Pros:** it separates every card, with no hand work. It uses `burn::nn::Embedding`, so no new dependency. Old files keep working. Privacy is easy to test: row 0 exactly when the card is hidden.
**Cons:** rows are positions in the id-sorted pool, so a changed card list moves them. Rarely played cards learn slowly. Only the first target and first cost of an action get rows.

### B. More hand-written features (effect descriptors per card)

Add tags such as "draws N", "destroys all monsters" or "changes control" to
the scripts and encode them.

| Dimension | Assessment |
| --- | --- |
| Complexity | Medium: a descriptor vocabulary plus 535 scripts to annotate and test |
| Cost | A wider `CARD_F`; no new parameters to speak of |
| Generalisation | Best: a new card gets meaning from its tags at once |
| Upkeep | High: every new or changed script needs correct tags |

**Pros:** it is interpretable and works for unseen cards.
**Cons:** it takes a lot of manual work, and it is still lossy: two cards with the same tags still collide. A missed tag is a silent bug.

### C. Card-text embeddings from a language model

Precompute a vector per card from its text and ship it in `data/`.

| Dimension | Assessment |
| --- | --- |
| Complexity | Medium to high: an offline pipeline and a new data file with its schema |
| Cost | A larger `CARD_F` input (hundreds of numbers per card) |
| Generalisation | Good for new cards |
| Upkeep | Regenerate on every text change; depends on an outside model |

**Pros:** it needs no hand tagging, and new cards come with meaning.
**Cons:** it brings an outside dependency and a data pipeline into a project that avoids both. The vectors are not tuned to play, and the input gets larger.

### D. Hashed id buckets instead of pool rows

Use `id mod K` (or a hash of it) as the row.

| Dimension | Assessment |
| --- | --- |
| Complexity | As in A |
| Cost | As in A |
| Generalisation | As in A, but cards that share a bucket share a vector |
| Upkeep | None, and rows never move when cards are added |

**Pros:** a changed card list does not invalidate a trained table.
**Cons:** collisions come back unless K is much larger than 535. The pool is fixed by the owner's decision (535 cards), so the stability gain is small today.

## Trade-off analysis

The goal is to tell cards apart: understanding cards and choosing them for
decks. A does this completely, for the least code, with no upkeep. B and C
generalise better to new cards, but the card pool is closed (535 cards, an
owner decision), so that strength buys little here. They also cost manual
work (B) or an outside pipeline (C). D trades A's one weakness, row
stability, for collisions. Since the pool does not change, A's weakness is
handled more cheaply by a test that pins the order than by giving up exact
rows.

A keeps the features, so it can be combined with B later if card-level
generalisation is ever needed. A is the smallest step that closes the
measured gap.

## Consequences

- **Easier:** the network can learn per-card value (Pot of Greed against
  Raigeki in hand, in a decklist, as a target). M8 can judge decks with a
  network that knows which cards they hold.
- **Harder:**
  - A change to the card list (a new card, a Token, a removed card) moves
    the rows after it, so a trained table no longer fits.
    `crates/ygo-ai/tests/encode.rs` pins the pool: 536 entries (535 cards and
    the Sheep Token) and a hash of their order. That test fails first. The
    network must then be retrained, or its table rows remapped, before the
    change ships.
  - Only first targets and first costs have rows. Actions with several
    targets rely on the mean of their features for the rest.
- **To revisit:**
  - If the card list ever changes, store the id list with the network (or
    in `data/networks/`) and remap rows on load instead of retraining.
  - If the table does not pay off in step 3's gate, report it and weigh
    option B before M8.

## Action items

1. [x] Rows in `encode`, `Widths::CARDS`, `ygo imitate --cards`, tests
   (privacy, the collided pair, order pinned, a file round-trips), in
   `aa872ef`.
2. [x] Step 2: imitation of the shipped network on all 144 deck pairs:
   94.8% held-out agreement, value error 0.758, 46.53% ±1.78 alone against
   the shipped network (`docs/network-v2-plan.md`).
3. [x] Measure the table's cost in play speed: about 15% slower a
   decision on one thread (10% more instructions), recorded in
   `docs/network-v2-plan.md`.
4. [x] Step 3: broad self-play and the shipping gate. Run 1 (from the
   imitation bootstrap) shipped nothing; run 2 (the shipped weights with a
   silent table, training on from the latest candidate) did: alone 54.95%
   ±1.29 overall and 54.13% ±1.86 in the non-Exodia mirrors, with search
   52.67% ±4.00 (`docs/network-v2-plan.md`).

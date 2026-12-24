# One model that plays and builds the deck

Owner (2026-12-24): one model that both plays and builds the best deck for
them, and M7 (the league) is skipped for it. "Best" is measured as before:
against the six enemy decks, a deck-out win counted as a draw, and decks
that lock themselves rejected.

| Step | State |
| --- | --- |
| 1. The network sees what cards do (inputs from the card text) | done |
| 2. Today's network takes the new inputs at weight zero, then trains | loading done, training to do |
| 3. Deck building as decisions of the same network: one card at a time from the save A collection, within the ban list, with a forecast of how the deck will do | to do |
| 4. Both trained together, some games on fixed decks | to do; needs a GPU or a proper computer |
| 5. Gate: its deck beats `save_a_tuned_40` on fresh games, and it plays at least as well as `data/networks/best.bpk` | to do |

## Step 1: inputs from the card text (2026-12-24)

Before, the network knew a Spell or Trap by its kind, subtype and how its
script starts, not by what it does. Of the 509 Main Deck cards 162 shared
their look with another card, 152 of them Spells and Traps: Pot of Greed,
Raigeki, Dark Hole and Heavy Storm were one card. A model like that cannot
choose a deck.

`ygo_ai::meaning` reads the modern card text into fixed numbers: what is
done, to whose cards and how many (draw, search, destroy a monster, take
control, ...), damage, Life Points, ATK, DEF and Level sizes and limits,
when it starts, what it works on, the Types and Attributes it names. The
encoder adds the cards the text names (`CardStats::names`). The card's
name and id still never reach the network. `CardStats` carries the text;
each text is read once per thread.

It looks for phrases, it does not know the rules: some cards read roughly
(Solemn Judgment's "half" is a flag and a stand-in amount). The script and
the engine decide what a card does; this is only what the network is told.
A new wording may need a new phrase in `meaning.rs`. The look-alike test
fails if two non-Normal cards of the pool come out the same, and
`tests/meaning.rs` pins what well-known cards read as.

Only some Normal Monsters still share a look: same Type, Attribute, Level,
ATK and DEF, so the same card in play. The four Exodia limbs are among
them; a deck builder must know they are different cards, which step 3 has to
handle.

## Step 2: old networks

`Net::from_bytes` also accepts files saved before these inputs: it adds
them at weight zero, so the network plays as it did. Saved again, the file
has the new size. Changing the number of text inputs later needs the same
care, because a file trained with them no longer fits.

Checked with the shipped network (2026-12-24, old and new program, same
seeds): 1,200 games of the network against itself, 200 against each enemy
deck, and 12 games of the network-guided search gave the same records, move
for move. The wider input costs speed: 46 to 47 games/s against 64 to 70
for the network alone (4 threads, the owner's phone), and the search took
16.6 s against 13.1 s.

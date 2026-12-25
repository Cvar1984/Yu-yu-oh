# Audit of the web game, the card scripts and the rules (2026-12-25)

The owner reported two bugs and asked for an audit of the whole web game and
of every card effect and rule. Every script was read again against its text in
`cards.json`, and the engine against the modern rules and the house rules.
Rule and card fixes have tests, mostly in
`crates/ygo-cards/tests/audit_rules.rs`; the ones without their own are marked.

## The two reported bugs

| Bug | Cause | Fix |
| --- | --- | --- |
| Prohibition could not choose any card | It offered only names already visible, and the page showed none of those lying on the table or in a Graveyard. | Any of the 536 names may be declared (`Flow::Declare`, `Action::Declare`); the page has a search field and shows each card. The card's text then says which name it holds. |
| Magician of Faith showed the wrong pictures | The trigger dialog drew Magician of Faith itself for every target. | The trigger opens a dialog with the real cards to pick from. The same dialog serves all effects with targets. |

## The web page

- Costs and Tributes are picked on their own, after the targets; the
  Activate / Cancel sheet shows what is paid.
- A choice lists all its cards with picture and place, also those on the table.
- The Forceful Sentry (and any pick from the opponent's hand) showed cards
  that could not be seen: `Observation::find` gives them as shown.
- A changed Type (DNA Surgery) shows on the card.
- `tools/web_dom_check.js` plays whole games by tapping, without a browser
  (jsdom), and checks every tile's picture and name. `tools/web_taps.js` holds
  the taps, shared with `tools/web_ui_check.js` (Playwright).

## Rules (engine)

| Finding | Now |
| --- | --- |
| Drawing from an empty Deck by an effect did nothing. | It loses the game (`docs/handoff.md`: "lose when you must draw from an empty Deck"); both players at once is a draw. |
| A Set card could use its trigger (Messenger of Peace asked for 100 LP while face-down). | Only face-up cards on the field trigger; Kiseitai is the exception (`Effect::while_face_down`). |
| A monster that changed control could not change position or be Flip Summoned that turn, and could attack again. | A control change is not entering the field: neither is reset. |
| A borrowed monster stayed when its owner had no free zone. | It goes to the Graveyard. |
| +700 ATK, a lock or a scheduled destruction stayed on a monster that left the field, or turned face-down, and came back the same turn. | They end; a once-per-turn effect may be used again. |
| A Continuous, Equip or Field card destroyed before its effect resolved still took effect (Swords of Revealing Light). | It resolves without effect. |
| An Equip Spell negated by Imperial Order stayed on the field, attached to nothing. | It goes to the Graveyard. |
| Counter Traps could not answer in the Damage Step. | They can. |
| Chain Energy did not charge Special Summons by a card's own procedure, and refused a player's last 500 LP. | It charges them; paying your last LP is legal. |
| With two links of the same card on a chain, a negation or a new target hit the first one. No own test. | It takes the last one. |
| A monster could be equipped to a face-down monster by an effect. | It cannot. |
| **Hidden information:** choosing among the opponent's face-down monsters (Bombardment Beetle) told the player, and the bots, what they were, and they remembered it. | They stay hidden until looked at. |

## Cards

| Card | Was wrong | Now |
| --- | --- | --- |
| Toons with Tributes, all Ritual Spells, Magical Labyrinth | Refused on a full field, though the Tribute frees a zone | Allowed (Magical Labyrinth on a full field: no own test) |
| Magical Labyrinth | Tributed the wall on resolution | A cost; the wall must be yours |
| Thunder Dragon, The Flute of Summoning Dragon | "Up to 2" forced two | Asks after the first |
| Maha Vailo, Eternal Rest, Armored Glass, Tailor of the Fickle | Counted Shadow Spell and Spellbinding Circle as Equip Cards | Real Equip Cards only |
| Tailor of the Fickle | Snatch Steal moved without its control; Premature Burial could move to a monster in the Graveyard | Control moves too; Premature Burial cannot move |
| Nobleman of Crossout, Nobleman of Extermination | Stopped halfway under Banisher of the Light; Decks not shuffled | Finish, and shuffle (Extermination: no own test) |
| Chain Destruction | Searched Deck not shuffled | Shuffled (no own test) |
| Morphing Jar #2 | Counted Tokens | Does not |
| Type Zero Magic Crusher | Only in your own Main Phase | A fast effect, in either turn |
| Cold Wave | Any time in Main Phase 1 | Only as the first thing in it |
| Drill Bug | Not when attacked | Any battle damage it inflicts |
| Snake Fang | Not in the Damage Step | Allowed, like Rush Recklessly |
| Cocoon of Evolution | Accepted a face-down Petit Moth | Face-up only |
| Ameba, Griggle, the Toons | Worked while face-down | Face-up only |
| Trap Hole, House of Adhesive Tape, Eatgaboon | Missed a summon in face-up Defense Position (Light of Intervention) | Answer it |
| Magician of Faith, Mask of Darkness | Took a target that had left the Graveyard | The effect does nothing |
| Elegant Egotist | Offered a choice with no free zone left (no own test) | Ends |

## Left as they are

- Prohibition declares its name on resolution; the text says on activation.
- Karate Man is destroyed in his controller's End Phase, which differs only
  when control changes in that turn.
- Time Wizard counts all face-up monsters for its damage, also one that was
  not destroyed.
- There is no window to respond in the Draw Phase or at the end of a Main
  Phase.
- The exceptions in `docs/card-audit.md` and the other simplifications in
  `docs/psv-plan.md`.

The shipped networks were trained under the old behaviour. They still load and
play; their strength under the corrected rules has not been measured.

# data

| File | Contents | In git |
| --- | --- | --- |
| `cards.json` | The 536 cards of the owner's game: LOB, MRD, SRL and PSV (Pharaoh's Servant, added 2026-11-21) (479) plus 57 EXTRA cards (Lord of D. added 2026-12-18); `in_game_index` says which list each sits under | yes, from the data bundle |
| `extra_cards.txt` | Names of the 57 EXTRA cards, for `refresh_cards.py` | yes |
| `banlist.json` | Copy limits (0, 1 or 2) from the owner's game, kept by hand; every player follows them | yes |
| `tokens.json` | Tokens cards create (Scapegoat's Sheep Token): id and name from YGOPRODeck, stats from the making card's text; never in a deck or collection (owner, 2026-11-23) | yes |
| `decks/*.json` | The six enemy decks (`for: "enemy"`, the league's fixed opponents) and the owner's decks (`for: "owner"`: five themed ones, WATER, DARK, EARTH, Pyro, Dragon, built by `tools/deck_theme.py` from the whole pool, and the owner's Exodia deck), with results in `notes` | yes |
| `built/*.json`, `built/*.md` | Decks built by the deck builder (`ygo build-deck`, M8) and their reports (fresh-seed scores next to the fixed deck's, head to head, odds, every round); `for: "owner"`, outside `decks/` so they join neither the gauntlet nor the league. `e1_toon` (2026-12-15): 20 rounds from E1 Toon | yes |
| `networks/best.bpk` | The best trained network (burn checkpoint, from `ygo train`; wide widths with a card table, `Widths::CARDS`, 4.4 MB, 2026-12-05), the `network` bot, the default opponent of `ygo play` and the browser game; replaced only when a new one passes the shipping rule (`tools/ship_check.py`, `docs/network-v2-plan.md`) | yes |
| `../images/full`, `../images/small` | One JPEG per card id | no: Konami-owned, fetched locally |

Card id is the key everywhere: it is the card's official password, and every
other file refers to it. Names in `banlist.json` and the decks are comments
for humans; the loader checks ids only.

`../tools/refresh_cards.py` rebuilds `cards.json` and downloads missing images.
On 2026-11-21 YGOPRODeck returned new ids for two EXTRA cards (La Jinn the
Mystical Genie of the Lamp 97590747, Ultimate Offering 80604091; the file
keeps 97590748 and 80604092, which decks and collections use), so the PSV
cards were merged in by hand from a refresh instead of replacing the file.
The save games' collections and decks were removed on 2026-11-28 (owner):
every deck now uses the whole card pool under the ban list.

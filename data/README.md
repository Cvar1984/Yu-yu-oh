# data

| File | Contents | In git |
| --- | --- | --- |
| `cards.json` | The 536 cards of the owner's game: LOB, MRD, SRL and PSV (Pharaoh's Servant, added 2026-11-21) (479) plus 57 EXTRA cards (Lord of D. added 2026-12-18); `in_game_index` says which list each sits under | yes, from the data bundle |
| `extra_cards.txt` | Names of the 57 EXTRA cards, for `refresh_cards.py` | yes |
| `banlist.json` | Copy limits from the owner's game (the red 1s and 2s of its card index, `docs/game-card-index.txt`, 2026-12-18: 28 cards at 1, 4 at 2); every player follows them | yes |
| `tokens.json` | Tokens cards create (Scapegoat's Sheep Token): id and name from YGOPRODeck, stats from the making card's text; never in a deck or collection (owner, 2026-11-23) | yes |
| `decks/*.json` | The owner's in-game save slots (`for: "owner"`, 2026-12-18): slot 1, their Exodia deck (`owner_exodia_40.json`), and slot 3 (`owner_slot3_40.json`), with results in `notes`. The six enemy decks and the five themed owner decks broke the game's limits and were removed (owner, 2026-12-18); `for: "enemy"` still marks a league opponent | yes |
| `bench/*.json` | Held-out decks for judging how well a network plays any deck (`docs/generalization-plan.md`, 2026-12-18): 16 random legal decks, 4 mutants of each save slot and 16 the network filled around six random cards (`--core 6 --seed 9101`, 2026-12-26), written by `ygo gen-decks`; never trained on, `for: "enemy"` | yes |
| `built/*.json`, `built/*.md` | Decks built by the deck builder (`ygo build-deck`, M8) and their reports; `for: "owner"`, outside `decks/` so they join neither the gauntlet nor the league. Also `owner_network_40.json`, the best deck so far, found while training the network that picks decks (`ygo train --build`), results in its `notes`; `tools/best_deck.py` replaces it when a stronger one comes. The eight theme decks (owner, 2026-12-27: `owner_fire_40.json`, water, earth, wind, light, dragon, fusion, reborn) have their plan and results in `notes`. The browser game offers every deck here | yes |
| `networks/best.bpk` | The best trained network (burn checkpoint, from `ygo train`; wide widths with a card table, `Widths::CARDS`, 5.4 MB; shipped 2026-12-26: it learned the moves and values of the network of 2026-12-19 and to pick decks, `docs/one-model-plan.md`), the `network` bot (and `network-search` when `search.bpk` is missing), the default opponent of `ygo play` and the browser game; replaced only when a new one passes the shipping rule (`tools/ship_check.py`, `docs/network-v2-plan.md`) | yes |
| `networks/search.bpk` | The network the `network-search` bot plays with (burn checkpoint, 4.4 MB; shipped 2026-12-21 from 400-step self-play on the owner's decks; owner, 2026-12-21: self-play made networks better guides for the search and worse players alone); replaced only when a new one passes the shipping rule with search on both sides (`tools/ship_check.py --search`); the browser game loads it as `data/search.bpk` | yes |
| `networks/builder.bpk` | The network that picks decks for `ygo pick-deck` ; the same network as `best.bpk` since 2026-12-26 | yes |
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

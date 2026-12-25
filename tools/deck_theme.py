#!/usr/bin/env python3
"""Builds a themed deck from the whole card pool, judged by the network
(owner, 2026-11-28: WATER, DARK, EARTH, Pyro and Dragon decks from the card
index, at least 15 theme monsters). A stopgap until M8's deck builder.

1. Seed: a staple core of Spells and Traps (the ban list's one-ofs and the
   cards the league's best decks kept), the theme's support cards, and the
   theme's monsters by ATK: Level 4 or lower first, then a few Tribute
   monsters.
2. Search: each round swaps one copy for another card (a theme monster, a
   Spell or Trap, or now and then any Main Deck monster) under the copy
   limits, keeping at least 15 theme monsters. The candidate plays the
   same games as the deck it would replace (the network on both sides,
   against each opponent deck), and replaces it only if it scores better.
   A win by Life Points or Exodia counts 1; a deck-out win (either side's)
   or a draw counts a half (owner, 2026-11-22).
3. Report: the seed deck and the searched deck, each measured on seeds the
   search never saw; the better of the two is saved, with both numbers in
   its notes. (With 180 games a round the search often keeps swaps that
   only looked better by luck: on 2026-11-28 the searched WATER deck scored
   below its seed on fresh seeds.)

Usage (release build first):
  tools/deck_theme.py --theme water --out data/decks/owner_water_40.json \
      <opponent decks>.json [--rounds 60] [--games 30] [--final-games 250]
(The enemy decks it was first run against were removed on 2026-12-18.)
"""
import argparse
import json
import math
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
YGO = ROOT / "target" / "release" / "ygo"
SIZE = 40
MIN_THEME = 15

THEMES = {
    "water": ("WATER", lambda c: c["attribute"] == "WATER", ["Umiiruka"]),
    "dark": ("DARK", lambda c: c["attribute"] == "DARK", ["Mystic Plasma Zone", "Mystic Plasma Zone"]),
    "earth": ("EARTH", lambda c: c["attribute"] == "EARTH", ["Gaia Power"]),
    "pyro": ("Pyro", lambda c: c["race"] == "Pyro", ["Molten Destruction"]),
    "dragon": ("Dragon", lambda c: c["race"] == "Dragon", ["Mountain", "Dragon Treasure"]),
}
CORE = [
    "Pot of Greed", "Graceful Charity", "Graceful Charity", "Graceful Charity", "Raigeki", "Dark Hole",
    "Change of Heart", "Monster Reborn", "Swords of Revealing Light", "Mystical Space Typhoon",
    "Dust Tornado", "Dust Tornado", "Mirror Force", "Mirror Force", "Mirror Force",
    "Trap Hole", "Trap Hole", "Trap Hole",
]


def load_pool():
    cards = json.loads((ROOT / "data/cards.json").read_text())["cards"]
    ban = json.loads((ROOT / "data/banlist.json").read_text())
    limits = {l["id"]: l["limit"] for l in ban["limits"]}
    default = ban["default_limit"]
    main = [c for c in cards if c["type"] != "Fusion Monster"]
    return {c["id"]: c for c in main}, {c["name"]: c["id"] for c in main}, lambda i: limits.get(i, default)


def is_monster(c):
    return "Monster" in c["type"]


def seed_deck(pool, by_name, limit, theme):
    label, is_theme, support = THEMES[theme]
    counts = {}
    for name in CORE + support:
        i = by_name[name]
        counts[i] = counts.get(i, 0) + 1
    monsters = [c for c in pool.values() if is_monster(c) and is_theme(c)]
    room = SIZE - sum(counts.values())
    high_room = max(3, room // 5)
    low = sorted((c for c in monsters if c["level"] <= 4), key=lambda c: (-c["atk"], c["id"]))
    high = sorted((c for c in monsters if c["level"] >= 5), key=lambda c: (-c["atk"], c["id"]))
    for group, quota in ((high, high_room), (low, room - high_room), (high + low, room)):
        for c in group:
            while sum(counts.values()) < SIZE and quota > 0 and counts.get(c["id"], 0) < limit(c["id"]):
                counts[c["id"]] = counts.get(c["id"], 0) + 1
                quota -= 1
            if quota == 0 or sum(counts.values()) == SIZE:
                break
    return counts


def theme_count(counts, pool, is_theme):
    return sum(n for i, n in counts.items() if is_monster(pool[i]) and is_theme(pool[i]))


def deck_json(counts, pool, name, notes):
    main = sorted(counts.items(), key=lambda kv: (not is_monster(pool[kv[0]]), pool[kv[0]]["name"]))
    return {"schema_version": 1, "name": name, "for": "owner", "notes": notes,
            "main": [{"id": i, "name": pool[i]["name"], "count": n} for i, n in main], "extra": []}


def score(deck, opponents, games, seed, tmp):
    """Score over the opponents (0 to 1), and the games it is from."""
    path = Path(tmp) / "candidate.json"
    path.write_text(json.dumps(deck))
    total, n = 0.0, 0
    for k, opp in enumerate(opponents):
        out = subprocess.run(
            [str(YGO), "sim", str(path), str(opp), "-n", str(games), "--seed", str(seed + k * 100_000),
             "--threads", "4", "--bot-a", "network", "--bot-b", "network"],
            cwd=ROOT, capture_output=True, text=True, check=True).stdout
        a = re.search(r"A wins by: Life Points (\d+), deck-out (\d+), Exodia (\d+)", out)
        b = re.search(r"B wins by: Life Points (\d+), deck-out (\d+), Exodia (\d+)", out)
        draws = int(re.search(r"overall: .*draws (\d+), n (\d+)", out).group(1))
        lp, a_out, ex = map(int, a.groups())
        total += lp + ex + 0.5 * (a_out + int(b.group(2)) + draws)
        n += games
    return total / n, n


def check_legal(deck, tmp):
    path = Path(tmp) / "check.json"
    path.write_text(json.dumps(deck))
    out = subprocess.run([str(YGO), "check-deck", str(path)], cwd=ROOT, capture_output=True, text=True)
    return out.returncode == 0 and "legal" in out.stdout


def main():
    p = argparse.ArgumentParser()
    p.add_argument("opponents", nargs="+")
    p.add_argument("--theme", required=True, choices=sorted(THEMES))
    p.add_argument("--out", required=True)
    p.add_argument("--rounds", type=int, default=60)
    p.add_argument("--games", type=int, default=30, help="games per opponent in the search")
    p.add_argument("--final-games", type=int, default=250, help="games per opponent in the report")
    p.add_argument("--seed", type=int, default=1)
    args = p.parse_args()
    pool, by_name, limit = load_pool()
    label, is_theme, _ = THEMES[args.theme]
    opponents = [Path(o).resolve() for o in args.opponents]
    rng = random.Random(args.seed)
    theme_monsters = sorted(i for i, c in pool.items() if is_monster(c) and is_theme(c))
    spells_traps = sorted(i for i, c in pool.items() if not is_monster(c))
    any_monsters = sorted(i for i, c in pool.items() if is_monster(c))
    name = f"{label} (full pool)"
    with tempfile.TemporaryDirectory() as tmp:
        seed = seed_deck(pool, by_name, limit, args.theme)
        assert check_legal(deck_json(seed, pool, name, ""), tmp), "the seed deck is legal"
        counts = dict(seed)
        best, _ = score(deck_json(counts, pool, name, ""), opponents, args.games, args.seed, tmp)
        print(f"{label} seed: {theme_count(counts, pool, is_theme)} theme monsters, score {best:.4f}", flush=True)
        kept = 0
        for r in range(args.rounds):
            out_id = rng.choice([i for i, n in counts.items() for _ in range(n)])
            roll = rng.random()
            in_id = rng.choice(theme_monsters if roll < 0.45 else spells_traps if roll < 0.9 else any_monsters)
            if in_id == out_id or counts.get(in_id, 0) >= limit(in_id):
                continue
            cand = dict(counts)
            cand[out_id] -= 1
            if cand[out_id] == 0:
                del cand[out_id]
            cand[in_id] = cand.get(in_id, 0) + 1
            if theme_count(cand, pool, is_theme) < MIN_THEME:
                continue
            s, _ = score(deck_json(cand, pool, name, ""), opponents, args.games, args.seed, tmp)
            verdict = "keep" if s > best else "no"
            print(f"  round {r + 1}: -{pool[out_id]['name']} +{pool[in_id]['name']}: {s:.4f} ({verdict})", flush=True)
            if s > best:
                counts, best, kept = cand, s, kept + 1
        # The report: seed and result on seeds the search never saw.
        fresh = args.seed + 7_000_000
        report = []
        for label_, c in (("seed", seed), ("searched", counts)):
            s, n = score(deck_json(c, pool, name, ""), opponents, args.final_games, fresh, tmp)
            e = 1.96 * math.sqrt(s * (1 - s) / n)
            report.append((label_, s, e, n))
            print(f"{label} {label_} deck on fresh seeds: {s:.1%} ±{e:.1%} ({n} games)", flush=True)
        searched_wins = report[1][1] > report[0][1]
        final = counts if searched_wins else seed
        _, s, e, n = report[1] if searched_wins else report[0]
        notes = (f"Owner 2026-11-28: a {label} deck from the whole card pool under the ban list, at least "
                 f"{MIN_THEME} {label} monsters (it has {theme_count(final, pool, is_theme)}). Built by "
                 f"tools/deck_theme.py: seeded from a staple core, {label} support and the strongest {label} "
                 f"monsters, then {args.rounds} swap rounds ({kept} kept); the network on both sides against "
                 f"{len(opponents)} opponent decks, deck-out wins and draws counting a half. On fresh seeds ({n} games): "
                 f"seed deck {report[0][1]:.1%} ±{report[0][2]:.1%}, searched deck {report[1][1]:.1%} "
                 f"±{report[1][2]:.1%}; this is the {'searched' if searched_wins else 'seed'} deck.")
        deck = deck_json(final, pool, name, notes)
        assert check_legal(deck, tmp), "the result is legal"
    Path(args.out).write_text(json.dumps(deck, indent=1, ensure_ascii=False) + "\n")
    print(f"saved {args.out}", flush=True)


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Keeps data/built/owner_network_40.json the strongest deck known (owner,
2026-12-26: the browser game always offers it; scripts/build-web.sh copies it).

The shipped network plays both sides and a deck-out counts as a draw. The
candidates are screened against the shipped decks and six held-out ones; the
best then meets the current deck on new games, against the same opponents and
head to head. With --replace it takes the current deck's place if its 95%
interval is clearly better in one of the two and not clearly worse in the other.

Usage (release build first; a seed no run has used):
  tools/best_deck.py checkpoints/kaggle-3/deck-*.json --seed 96000000 --replace
"""
import argparse
import json
import math
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
YGO = ROOT / "target" / "release" / "ygo"
BEST = ROOT / "data" / "built" / "owner_network_40.json"


def match(a, b, games, seed, threads):
    """(points, games) of deck a against deck b."""
    out = subprocess.run(
        [str(YGO), "sim", str(a), str(b), "-n", str(games), "--seed", str(seed),
         "--bot-a", "network", "--bot-b", "network", "--threads", str(threads)],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout
    won, drawn, n = map(int, re.search(r"overall: .*\(A (\d+), B \d+, draws (\d+), n (\d+)\)", out).groups())
    outs = sum(map(int, re.findall(r"wins by: .*deck-out (\d+)", out)))
    mine = int(re.search(r"A wins by: .*deck-out (\d+)", out)[1])
    return won - mine + (drawn + outs) / 2, n


def score(deck, opponents, games, seed, threads):
    """Mean score and half its 95% interval."""
    results = [match(deck, o, games, seed + i * 100_000, threads) for i, o in enumerate(opponents)]
    n = sum(r[1] for r in results)
    mean = sum(r[0] for r in results) / n
    return mean, 1.96 * math.sqrt(mean * (1 - mean) / n)


def better(field, head):
    """Each a (difference, half-width): clearly better in one, not clearly worse in the other."""
    return (field[0] > field[1] or head[0] > head[1]) and field[0] > -field[1] and head[0] > -head[1]


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("decks", nargs="+", type=Path)
    p.add_argument("--seed", type=int, required=True)
    p.add_argument("--games", type=int, default=200, help="per opponent in the screening; five times as many after it")
    p.add_argument("--threads", type=int, default=4)
    p.add_argument("--replace", action="store_true")
    args = p.parse_args()
    opponents = sorted((ROOT / "data" / "decks").glob("*.json")) + [
        ROOT / "data" / "bench" / f"bench-{n}.json"
        for n in ("random-000", "random-001", "random-002", "random-003", "slot3-000", "slot3-001")]
    screened = []
    for d in args.decks:
        s, half = score(d.resolve(), opponents, args.games, args.seed, args.threads)
        screened.append((s, d.resolve()))
        print(f"{d}: {s:.1%} ±{half:.1%}", flush=True)
    new = max(screened)[1]
    seed, games = args.seed + 10_000_000, 5 * args.games
    (a, ha), (b, hb) = (score(d, opponents, games, seed, args.threads) for d in (new, BEST))
    h, hh = score(new, [BEST], 4 * games, seed + 5_000_000, args.threads)
    total = games * len(opponents)
    print(f"{new.name} {a:.1%} ±{ha:.1%}, current {b:.1%} ±{hb:.1%} over {total} new games each; "
          f"head to head {h:.1%} ±{hh:.1%} over {4 * games}")
    if not better((a - b, math.hypot(ha, hb)), (h - 0.5, hh)):
        print("VERDICT: the current deck stays")
        return
    print("VERDICT: clearly better")
    if args.replace:
        old, deck = json.loads(BEST.read_text()), json.loads(new.read_text())
        deck.update(name=old["name"], notes=(
            f"tools/best_deck.py --seed {args.seed}, best.bpk playing both sides, a deck-out counted as a draw: "
            f"{a:.1%} ±{ha:.1%} over {total} games against the shipped decks and six of data/bench; "
            f"{h:.1%} ±{hh:.1%} over {4 * games} against the best deck before it."))
        BEST.write_text(json.dumps(deck, indent=2, ensure_ascii=False) + "\n")
        print(f"replaced {BEST.relative_to(ROOT)}; rebuild the page with scripts/build-web.sh")


if __name__ == "__main__":
    assert better((.02, .01), (0, .01)) and not better((.02, .01), (-.02, .01)) and not better((0, .01), (0, .01))
    main()

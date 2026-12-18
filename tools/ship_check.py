#!/usr/bin/env python3
"""The shipping rule for a new network (owner, 2026-12-05,
docs/network-v2-plan.md): a candidate replaces data/networks/best.bpk only
if, against the shipped network on fresh seeds,

1. alone against alone, every shipped deck's mirror (--mirror-games a deck)
   and each side of every pairing with the Exodia deck (--exodia-games a
   side): the 95% interval lies above 50% overall AND in the mirrors of the
   decks other than Exodia;
2. search against search (100 iterations), every deck's mirror
   (--search-games a deck): the 95% interval reaches 50% (not clearly worse).

Draws count half. Prints every result and a verdict; changes nothing.

Usage (release build first):
  tools/ship_check.py checkpoints/v2/run-2/gen-4.bpk --seed 9800000
"""
import argparse
import math
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
YGO = ROOT / "target" / "release" / "ygo"
EXODIA = "data/decks/owner_exodia_40.json"


def sim(a, b, bot_a, bot_b, games, seed, threads):
    out = subprocess.run(
        [str(YGO), "sim", a, b, "-n", str(games), "--seed", str(seed), "--bot-a", bot_a,
         "--bot-b", bot_b, "--threads", str(threads)],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout
    won, _, drawn, n = map(int, re.search(
        r"overall: A\s+[\d.]+% ±[\d.]+\s+\(A (\d+), B (\d+), draws (\d+), n (\d+)\)", out).groups())
    return won, drawn, n


def pooled(label, results):
    """Prints and returns (low, high) of the 95% interval of `results`, a
    list of (won, drawn, games)."""
    won = sum(r[0] for r in results)
    drawn = sum(r[1] for r in results)
    n = sum(r[2] for r in results)
    score = (won + drawn / 2) / n
    half = 1.96 * math.sqrt(score * (1 - score) / n)
    print(f"{label}: {score:.2%} ±{half:.2%} over {n} games", flush=True)
    return score - half, score + half


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("candidate", help="the candidate network file")
    p.add_argument("--seed", type=int, required=True, help="first seed; use seeds no run trained on")
    p.add_argument("--mirror-games", type=int, default=250)
    p.add_argument("--exodia-games", type=int, default=125)
    p.add_argument("--search-games", type=int, default=50)
    p.add_argument("--threads", type=int, default=4)
    args = p.parse_args()
    new = "neural:" + args.candidate
    decks = sorted(str(d.relative_to(ROOT)) for d in (ROOT / "data" / "decks").glob("*.json"))
    others = [d for d in decks if d != EXODIA]
    if not others:
        # Since 2026-12-18 the Exodia deck is the only shipped deck.
        raise SystemExit("ship_check: the rule judges the mirrors of decks other than Exodia, "
                         "and data/decks/ holds none; add decks first")

    print(f"# {args.candidate} against the shipped network")
    mirrors, pairings = {}, []
    for k, d in enumerate(decks):
        r = sim(d, d, new, "network", args.mirror_games, args.seed + k * 1000, args.threads)
        mirrors[d] = r
        print(f"  alone, {Path(d).stem} mirror: {(r[0] + r[1] / 2) / r[2]:.1%} ({r[2]})", flush=True)
    for k, o in enumerate(others):
        for side, (a, b) in enumerate([(EXODIA, o), (o, EXODIA)]):
            seed = args.seed + 100_000 + k * 1000 + side * 500
            r = sim(a, b, new, "network", args.exodia_games, seed, args.threads)
            pairings.append(r)
            print(f"  alone, new plays {Path(a).stem} against {Path(b).stem}: "
                  f"{(r[0] + r[1] / 2) / r[2]:.1%} ({r[2]})", flush=True)
    low_all, _ = pooled("alone, overall", list(mirrors.values()) + pairings)
    low_others, _ = pooled("alone, non-Exodia mirrors", [mirrors[d] for d in others])
    pooled("alone, Exodia mirror", [mirrors[EXODIA]])
    pooled("alone, Exodia pairings", pairings)
    search = []
    for k, d in enumerate(decks):
        r = sim(d, d, "neural-search:" + args.candidate, "network-search", args.search_games,
                args.seed + 200_000 + k * 1000, args.threads)
        search.append(r)
        print(f"  search, {Path(d).stem} mirror: {(r[0] + r[1] / 2) / r[2]:.1%} ({r[2]})", flush=True)
    _, high_search = pooled("search, all mirrors", search)
    passed = low_all > 0.5 and low_others > 0.5 and high_search >= 0.5
    print(f"VERDICT: {'passes' if passed else 'fails'} (alone overall low {low_all:.2%}, "
          f"non-Exodia mirrors low {low_others:.2%}, search high {high_search:.2%})")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Serves the browser game on this machine and saves every duel the player
wins to records/owner/ (git-ignored), one replayable record per duel:

  scripts/build-web.sh && tools/serve_web.py [--port 8765]
"""
import argparse
import datetime
import hashlib
import json
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIMIT = 5_000_000


def is_win(body):
    """Whether `body` is a finished game record won by the human (player 0)."""
    try:
        lines = [json.loads(line) for line in body.decode().splitlines()]
        return (lines[0]["line"] == "header" and lines[0]["players"][0] == "human"
                and lines[-1]["line"] == "result" and lines[-1]["result"]["Win"]["winner"] == 0)
    except (ValueError, KeyError, IndexError, TypeError):
        return False


def save(body, folder):
    """Saves the record once, however often it is sent."""
    folder.mkdir(parents=True, exist_ok=True)
    mark = hashlib.sha256(body).hexdigest()[:12]
    if not any(folder.glob(f"*-{mark}.jsonl")):
        (folder / f"{datetime.datetime.now():%Y-%m-%d-%H%M%S}-{mark}.jsonl").write_bytes(body)


class Handler(SimpleHTTPRequestHandler):
    wins = ROOT / "records" / "owner"

    def do_POST(self):
        size = int(self.headers.get("Content-Length") or 0)
        # Another site's page cannot send this type here without permission.
        if (self.path != "/win" or not 0 < size <= LIMIT
                or self.headers.get("Content-Type") != "application/x-ndjson"):
            return self.send_error(400)
        body = self.rfile.read(size)
        if not is_win(body):
            return self.send_error(400)
        save(body, self.wins)
        self.send_response(204)
        self.end_headers()


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--port", type=int, default=8765)
    port = p.parse_args().port
    print(f"http://127.0.0.1:{port}/", flush=True)
    dist = ROOT / "web" / "play" / "dist"
    ThreadingHTTPServer(("127.0.0.1", port), partial(Handler, directory=str(dist))).serve_forever()

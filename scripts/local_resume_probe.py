"""Replay two local GSI recording boundaries through independent daemon processes.

Reads a supplied archive in SQLite read-only mode. The smoke agent uses temporary
Steam, Dota and data directories. Only game-state sections needed for recognition
are replayed, and the original player's identity is replaced.
"""
import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile
import time

from smoke import Agent, STEAM_ID, TOKEN, require


def load_packet(db, recording, last):
    order = "DESC" if last else "ASC"
    row = db.execute(f"""
        SELECT p.raw_json, p.received_at
        FROM gsi_packets p JOIN matches m ON m.id=p.match_id
        WHERE m.id=? AND m.dota_match_id LIKE 'local:%'
        ORDER BY p.id {order} LIMIT 1
    """, (recording,)).fetchone()
    require(row, f"No local recording #{recording} in source archive")
    raw = json.loads(row[0])
    require(str(raw["map"]["matchid"]) == "0", "Expected a zero-ID local match")
    packet = {key: raw[key] for key in ("map", "player", "hero", "abilities", "items") if key in raw}
    packet["provider"] = {"appid": 570, "steamid": STEAM_ID, "timestamp": raw["provider"]["timestamp"]}
    packet["auth"] = {"token": TOKEN}
    packet["player"]["steamid"] = STEAM_ID
    for key in ("name", "personaname", "accountid", "account_id"):
        packet["player"].pop(key, None)
    return packet, row[1]


def probe(binary, pair):
    label, before, after, gap_ms, same = pair
    with tempfile.TemporaryDirectory(prefix="dk2b-local-restart-") as temporary:
        agent = Agent(binary, Path(temporary))
        try:
            agent.start()
            first = agent.ingest(before)["match_id"]
            agent.stop()
            # Reproduce the archive's real offline interval without a lengthy wait.
            # This is the freshly created one-packet test database.
            received = int(time.time() * 1000) - gap_ms
            with closing(sqlite3.connect(agent.db_path)) as test:
                require(test.execute("SELECT COUNT(*) FROM gsi_packets").fetchone() == (1,),
                        "Expected one fixture packet before daemon restart")
                test.execute("UPDATE gsi_packets SET received_at=?", (received,))
                test.execute("UPDATE matches SET first_seen=?,last_seen=?", (received, received))
                test.execute("UPDATE capture_sessions SET started_at=?,ended_at=?", (received, received))
                test.commit()
            agent.start()
            second = agent.ingest(after)["match_id"]
            agent.stop()
            require((first == second) == same, f"{label}: unexpected match assignment")
            require(agent.counts() == (1 if same else 2, 2, 2), f"{label}: packet loss or duplication")
            with closing(sqlite3.connect(agent.db_path)) as test:
                require(test.execute("SELECT COUNT(DISTINCT session_id) FROM gsi_packets").fetchone() == (2,),
                        f"{label}: restart did not create an independent capture session")
                require(not test.execute("PRAGMA foreign_key_check").fetchall(), f"{label}: broken references")
            print(f"PASS {label}: {before['map']['clock_time']}s -> {after['map']['clock_time']}s,"
                  f" archive gap {gap_ms / 1000:.1f}s, {'same' if same else 'distinct'} match, two sessions")
        finally:
            agent.stop(hard=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--pair", action="append", required=True, metavar="A:B:same|new",
                        help="Last packet in recording A and first packet in recording B")
    args = parser.parse_args()
    cases = []
    with closing(sqlite3.connect(args.archive.resolve().as_uri() + "?mode=ro", uri=True)) as source:
        source.execute("PRAGMA query_only=ON")
        source.execute("BEGIN")
        for value in args.pair:
            a, b, relation = value.split(":")
            require(relation in ("same", "new"), "Specify same or new for each boundary")
            before, t0 = load_packet(source, int(a), True)
            after, t1 = load_packet(source, int(b), False)
            require(t1 >= t0, "Source recordings are out of order")
            cases.append((f"#{a} -> #{b}", before, after, t1 - t0, relation == "same"))
    for pair in cases:
        probe(args.binary.resolve(strict=True), pair)


if __name__ == "__main__":
    main()

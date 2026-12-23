"""Exercise combat marks and tavern spans through the real recorder and archive socket."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile

from smoke import Agent, WebSocket, packet, require


def kill(victim, killer, clock):
    event = {"type": "CHAT_MESSAGE_HERO_KILL", "playerid1": victim, "playerid2": killer, "time": clock}
    return {"event_type": "generic_event", "game_time": int(clock) + 110, "data": json.dumps(event)}


def selected(port, match_id, clock=None):
    with closing(WebSocket(port)) as ws:
        if clock is None:
            ws.send("select_match", match_id)
        else:
            ws.send("seek_match", {"match_id": match_id, "clock_seconds": clock})
        while True:
            snapshot = ws.receive()
            require(not snapshot.get("error"), str(snapshot.get("error")))
            detail = snapshot.get("selected")
            if detail and detail["summary"]["id"] == match_id and detail["requested_clock"] == clock:
                return detail


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-combat-") as temp:
        agent = Agent(binary, Path(temp))
        try:
            agent.start()
            buffer = [kill(8, 7, 3.0), kill(5, 0, 4.25), kill(6, 0, 4.25), kill(0, 7, 8.5)]
            def record(clock, alive, events):
                value = packet(clock=clock)
                value["map"]["game_time"] = clock + 110
                value["player"].update(team_slot=0, player_slot=8)
                value["hero"].update(alive=alive, respawn_seconds=max(0, 15-clock) if not alive else 0)
                value["events"] = events
                return agent.ingest(value)["match_id"]
            match_id = record(0, True, [])
            record(5, True, buffer[:3])
            record(9, False, buffer)
            record(11, False, buffer)
            record(15, True, buffer)
            expected = {"notes": [], "events": [
                {"clock": 4.25, "kind": "kill", "other_slot": 5},
                {"clock": 4.25, "kind": "kill", "other_slot": 6},
                {"clock": 8.5, "kind": "death", "other_slot": 7},
            ], "tavern": [{"start": 9.0, "end": 11.0}]}
            require(selected(agent.port, match_id)["timeline"] == expected, "Live indexing lost/distorted events")
            with closing(sqlite3.connect(agent.db_path)) as db:
                require(db.execute("SELECT COUNT(*) FROM match_kill_events WHERE match_id=?", (match_id,)).fetchone()[0] == 4,
                        "Other players' kills must also be retained in SQLite")
            agent.stop()
            # Recreate an existing unindexed archive in the isolated fixture.
            with closing(sqlite3.connect(agent.db_path)) as db:
                for table in ("match_kill_events", "match_scoreboard_slots", "tavern_intervals", "scoreboard_index_progress"):
                    db.execute("DROP TABLE " + table)
                db.commit()
            agent.start()
            record(18, True, buffer)
            for clock in (9., 4.25, 18.):
                detail = selected(agent.port, match_id, clock)
                require(detail["timeline"] == expected, "Legacy backfill/seek counted buffered events twice")
                require(detail["clock"] <= clock, "Seeking changed the displayed archive cursor")
            print("PASS: all-player kill facts, local timeline, simultaneous events, observed tavern spans, restart, legacy archive and seeks")
        finally:
            agent.stop(hard=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    run(parser.parse_args().binary.resolve())

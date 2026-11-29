"""Two real daemon processes, a push-only UI subscriber, and a recorded timeline."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import tempfile
import time

from party_smoke import command, peer, until
from smoke import Agent, MockAi, STEAM_ID, WebSocket, packet, require


# (match clock, observed hero fields, observed gold). All other clocks in this
# smoke use the usual live Enigma fixture.
RESPAWN_FRAMES = (
    (101, {"alive": False, "respawn_seconds": 40, "buyback_cost": 700, "buyback_cooldown": 0}, 699),
    (102, {"alive": False, "respawn_seconds": 39, "buyback_cost": 700, "buyback_cooldown": 0}, 700),
    (103, {"alive": False, "respawn_seconds": 38, "buyback_cost": 700, "buyback_cooldown": 20}, 700),
    (104, {"alive": False}, None),
    (105, {"alive": False, "respawn_seconds": 0}, None),
    (106, {"alive": True, "respawn_seconds": 0}, 550),
)


def check_life_fields(state, expected_hero, gold):
    keys = ("alive", "respawn_seconds", "buyback_cost", "buyback_cooldown")
    observed = {key: state["hero"][key] for key in keys if key in state["hero"]}
    require(observed == expected_hero, f"Peer life state {observed}, expected {expected_hero}")
    player = state["player"]
    require(("gold" not in player if gold is None else player.get("gold") == gold),
            f"Peer gold {player.get('gold')}, expected {gold}")


def sample(clock, cooldown=None):
    value = packet(clock=clock)
    value["hero"].update(alive=True, xpos=25, ypos=10)
    if cooldown is not None:
        account = str(int(STEAM_ID) + 1)
        value["provider"]["steamid"] = value["player"]["steamid"] = account
        value["hero"].update(name="npc_dota_hero_enigma", mana=650, max_mana=1000,
                             xpos=225, ypos=20, mana_regen=3.5, health_regen=5)
        value["abilities"] = {
            "ability5": {"name": "enigma_black_hole", "ultimate": True, "level": 2,
                         "cooldown": cooldown, "max_cooldown": 180, "can_cast": cooldown == 0},
            "ability0": {"name": "enigma_malefice", "level": 1, "cooldown": 0, "can_cast": True},
            "ability2": {"name": "enigma_midnight_pulse", "level": 0, "can_cast": False},
            "ability6": {"name": "test_swapped_spell", "level": 1, "hidden": True},
        }
    return value


def expect_push(ws, clock=None, cooldown=None, stale=False):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        message = ws.receive()
        update = message.get("team_update", {})
        for member in update.get("teammates", []):
            frame = member["frame"]
            if member["stale"] != stale or frame["state"]["hero"]["name"] != "npc_dota_hero_enigma":
                continue
            if stale or (frame["clock"] == clock and
                         frame["state"]["abilities"]["ability5"]["cooldown"] == cooldown):
                if not stale:
                    state = frame["state"]
                    expected_regen = 3.5 if state["hero"]["alive"] else None
                    require(state.get("metrics", {}).get("mana_regen") == expected_regen and
                            state["position"]["x"] == 225,
                            "Nearby player's resource rates or position are inconsistent")
                    slots = frame["state"]["abilities"]
                    require(set(slots) == {"ability0", "ability2", "ability5"} and
                            slots["ability5"]["max_cooldown"] == 180 and slots["ability2"]["level"] == 0,
                            "Peer lost visible slot identities, unlearned spells or the cooldown scale")
                return frame["state"]
    raise AssertionError("No matching unsolicited teammate update")


def archived(agent, match_id, clock):
    with closing(WebSocket(agent.port)) as ws:
        ws.send("seek_match", {"match_id": match_id, "clock_seconds": clock})
        while True:
            message = ws.receive()
            require(not message.get("error"), str(message.get("error")))
            detail = message.get("selected") or {}
            if detail.get("requested_clock") == clock:
                return detail


def check_ai_context(agent, match_id, model, expected, clock=None):
    question = f"What can my teammate cast at {'this instant' if clock is None else clock}?"
    data = {"match_id": match_id, "question": question}
    if clock is not None:
        detail = archived(agent, match_id, clock)
        data["cursor"] = {"packet_id": detail["packet_id"], "requested_clock": clock}
    with closing(WebSocket(agent.port)) as ws:
        ws.send("ask_ai", data)
        while True:
            msg = ws.receive()
            require(not msg.get("error"), str(msg.get("error")))
            job = next((j for j in msg.get("ai_requests", []) if j["question"] == question), {})
            if job.get("status") in ("completed", "failed", "cancelled"):
                require(job["status"] == "completed", str(job.get("error")))
                break
    messages, = [r["body"]["messages"] for r in model.requests
                 if r["body"]["messages"][-1]["content"] == question]
    prompt = next(m["content"] for m in messages if " Snapshot: " in m["content"])
    context, _ = json.JSONDecoder().raw_decode(prompt.split(" Snapshot: ", 1)[1])
    ally, = context["teammates"]
    spell, = [ability for ability in ally["abilities"] if ability["name"] == "enigma_black_hole"]
    require(spell["name"] == "enigma_black_hole" and spell["availability"] == expected, repr(ally))


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-team-") as directory:
        players = []
        try:
            for name in ("carry", "enigma"):
                path = Path(directory) / name
                path.mkdir()
                players.append(Agent(binary, path))
                players[-1].start()
            a, b = players
            a_id, b_id = [until(p, lambda s: s["endpoint_id"], "identity")["endpoint_id"] for p in players]
            command(a, "invite", b_id)
            until(b, lambda s: peer(s, "incoming", a_id), "invite")
            command(b, "accept", a_id)
            until(a, lambda s: peer(s, "members", b_id), "accepted party")
            local = a.ingest(sample(100))["match_id"]
            with closing(WebSocket(a.port)) as ws:
                ws.sock.settimeout(30)
                first = ws.command("subscribe_team_updates")
                require(first["live_match_id"] == local, "Initial snapshot missing")
                b.ingest(sample(100, 0))
                expect_push(ws, 100, 0)
                # The receiver gets these transitions solely through peer push.
                for clock, hero, gold in RESPAWN_FRAMES:
                    value = sample(clock, 0)
                    value["hero"].update(hero)
                    if not hero["alive"]:
                        value["hero"]["health"] = 0
                    if gold is None:
                        del value["player"]["gold"]
                    else:
                        value["player"]["gold"] = gold
                    b.ingest(value)
                    check_life_fields(expect_push(ws, clock, 0), hero, gold)
                a.ingest(sample(115))
                # No refresh and no new GSI on A while B's spell changes.
                tick = time.perf_counter()
                b.ingest(sample(115, 160))
                expect_push(ws, 115, 160)
                print(f"Source GSI POST to receiving WebSocket: {(time.perf_counter()-tick)*1000:.1f} ms",
                      flush=True)
                require(archived(a, local, 99)["teammates"] == [], "A future ally leaked into an earlier cursor")
                for clock, expected in ((100, 0), (115, 160)):
                    row, = archived(a, local, clock)["teammates"]
                    assert row["frame"]["state"]["abilities"]["ability5"]["cooldown"] == expected
                b.stop(hard=True)
                expect_push(ws, stale=True)
                b.start()
                a.ingest(sample(121))
                b.ingest(sample(121, 153))
                expect_push(ws, 121, 153)
            with closing(MockAi()) as model:
                model.release.set()
                with closing(WebSocket(a.port)) as ws:
                    ws.command("save_ai", {"enabled": True, "base_url": model.base_url,
                                           "model": "fixture", "api_key": ""})
                check_ai_context(a, local, model, "Cooldown: 153 s")
                check_ai_context(a, local, model, "Ready", clock=100)
            a.stop()
            a.start()
            row, = archived(a, local, 115)["teammates"]
            require(not row["stale"] and row["frame"]["state"]["abilities"]["ability5"]["cooldown"] == 160,
                    "Historical cooldown changed after restart")
            for clock, hero, gold in RESPAWN_FRAMES:
                row, = archived(a, local, clock)["teammates"]
                require(row["frame"]["clock"] == clock and not row["stale"],
                        f"Wrong teammate frame for archived clock {clock}")
                check_life_fields(row["frame"]["state"], hero, gold)
            require(a.counts() == (1, 3, 3), "Peer packets polluted local GSI capture")
            print("PASS: unsolicited death, buyback and respawn updates, peer reconnect, "
                  "durable history, live and archive AI contexts.")
        finally:
            for player in players:
                player.stop(hard=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    run(parser.parse_args().binary.resolve())

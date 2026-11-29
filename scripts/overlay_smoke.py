"""Exercise the overlay planner against an isolated recorder and loopback AI fixture."""
import argparse
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import sqlite3
import tempfile
import threading
import time
import uuid

from smoke import Agent, WebSocket, packet, require


COMBO = ["enigma_midnight_pulse", "enigma_black_hole"]
WEAVER_OLD_ORDER = ["weaver_the_swarm", "weaver_geminate_attack", "weaver_shukuchi", "weaver_time_lapse"]
WEAVER_OPENING = ["weaver_the_swarm", "weaver_shukuchi"]
PRICES = {"blink": 2250, "black_king_bar": 4050, "arcane_boots": 1500,
          "force_staff": 2200, "refresher": 5000, "magic_wand": 450,
          "bfury": 4100, "hand_of_midas": 2200}


class Planner:
    def __init__(self):
        self.contexts = []
        self.release = threading.Event()
        self.started = threading.Event()
        model = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                context = json.loads(body["messages"][-1]["content"])
                model.contexts.append(context)
                model.started.set()
                model.release.wait(timeout=12)
                names = [name for name in context["eligible_purchases"] if name not in ("bfury", "hand_of_midas")]
                def picks(keys):
                    return [{"item": key, "reason": "Get into casting range.",
                             "reason_ru": "Займите позицию для применения заклинания.", "cost": 1}
                            for key in keys]
                selection = {"combo": context["abilities"] if context["choose_combo"] else list(reversed(COMBO))}
                if context["hero"] == "weaver" and context["choose_combo"]:
                    selection["combo"] = WEAVER_OLD_ORDER
                # An uncooperative provider can ignore its allow list.
                unsafe = ["bfury", "hand_of_midas"] if context["hero"] == "sniper" else []
                if context["selected_intent"]:
                    selection["purchases"] = picks(unsafe + names[:3])
                else:
                    selection["intents"] = [
                        {"purpose":"initiate","purchases":picks(unsafe + names[:3])},
                        {"purpose":"save_allies","purchases":picks(unsafe + names[2:5])},
                        {"purpose":"control","purchases":picks(unsafe + names[3:6])},
                    ]
                data = json.dumps({"choices": [{"message": {"role": "assistant",
                                                            "content": json.dumps(selection)}}]}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        self.http = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.http.serve_forever, daemon=True)
        self.thread.start()

    def close(self):
        self.release.set()
        self.http.shutdown()
        self.http.server_close()
        self.thread.join(5)


def sample(clock, cs, gpm):
    data = packet(clock=clock)
    data["hero"].update(name="npc_dota_hero_enigma", alive=True, mana=330)
    data["abilities"] = {
        f"ability{i}": {"name": name, "mana_cost": cost, "level": 1, "can_cast": True}
        for i, (name, cost) in enumerate(zip(COMBO, (65, 300)))
    }
    data["player"].update(last_hits=cs, gpm=gpm)
    return data


def ready(agent, previous=(), combo=COMBO):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        snapshot = agent.http("/health")[1]
        plan = snapshot.get("overlay_plan") or {}
        require(not plan.get("error"), f"Overlay planner failed: {plan.get('error')}")
        picks = plan.get("purchases") or []
        if 2 <= len(picks) <= 3 and not plan["generating"] and all(p["item"] not in previous for p in picks):
            require(plan["combo"] == combo, "Saved combo was replaced")
            require(all(PRICES[p["item"]] == p["cost"] for p in picks), "Model supplied the item price")
            require(not snapshot["ai_requests"], "Planning polluted the chat")
            return snapshot
        time.sleep(0.05)
    raise AssertionError("Timed out waiting for valid purchases")


def check_weaver(agent, model):
    # Only the game facts needed to reproduce the recorded 10:47 example.
    observed = packet(match_id="9876543212", clock=647)
    observed["hero"].update(name="npc_dota_hero_weaver", level=6, alive=True, mana=435,
                            max_mana=435, health=720, max_health=720)
    observed["abilities"] = {
        f"ability{i}": {"name": name, "can_cast": True, "ability_active": True, "passive": False,
                        "cooldown": 0, "max_cooldown": cooldown, "level": level, "ultimate": i == 3}
        for i, (name, cooldown, level) in enumerate(zip(
            ("weaver_the_swarm", "weaver_shukuchi", "weaver_geminate_attack", "weaver_time_lapse"),
            (45, 16, 6, 0), (1, 1, 3, 1)))
    }
    match_id = agent.ingest(observed)["match_id"]
    ready(agent, combo=WEAVER_OPENING)
    agent.stop()
    # Simulate upgrading an installation that already recorded the original four picks.
    with closing(sqlite3.connect(agent.db_path)) as db:
        with db:
            db.execute("UPDATE overlay_plans SET combo=? WHERE match_id=?", (json.dumps(WEAVER_OLD_ORDER), match_id))
            db.execute("""UPDATE recorded_overlay_plans SET plan=json_set(plan,'$.combo',json(?))
                       WHERE id=(SELECT max(id) FROM recorded_overlay_plans WHERE match_id=?)""",
                       (json.dumps(WEAVER_OLD_ORDER), match_id))
    agent.start()
    calls = len(model.contexts)
    observed["map"]["clock_time"] = 648
    agent.ingest(observed)
    ready(agent, combo=WEAVER_OPENING)
    require(len(model.contexts) == calls, "Repairing an old combo called the model again")
    with closing(WebSocket(agent.port)) as ws:
        old = ws.command("seek_match", {"match_id": match_id, "clock_seconds": 647})["selected"]
        require(old["replay"]["recorded"]["combo"] == WEAVER_OLD_ORDER,
                "Reading an old decision overwrote the originally recorded spell sequence")


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-overlay-") as directory:
        agent = Agent(binary.resolve(), Path(directory))
        model = Planner()
        try:
            knowledge = agent.data / "knowledge"
            knowledge.mkdir()
            for kind, data in {
                "items": {key: {"dname": key.replace("_", " ").title(), "cost": price} for key, price in PRICES.items()},
                "abilities": {key: {"mc": [cost]} for key, cost in zip(COMBO, (65, 300))},
            }.items():
                (knowledge / f"{kind}.json").write_text(json.dumps(data), encoding="utf-8")
            config = json.loads((agent.data / "config.json").read_text(encoding="utf-8"))
            config["ai"].update(enabled=True, base_url=f"http://127.0.0.1:{model.http.server_port}/v1")
            (agent.data / "config.json").write_text(json.dumps(config), encoding="utf-8")
            agent.start()
            match_id = agent.ingest(sample(60, 20, 300))["match_id"]
            require(model.started.wait(8), "First eligible GSI packet did not start planning")
            agent.ingest(sample(75, 22, 305))
            agent.ingest(sample(90, 23, 309))
            require(agent.counts() == (1, 3, 3), "Recorder stalled while planner was busy")
            model.release.set()
            snapshot = ready(agent)
            pace = snapshot["farm"]
            require((pace["cs_per_min"], pace["window_secs"], pace["gpm_change"]) == (6.0, 30, 9.0),
                    f"Incorrect farm pace: {pace}")
            original = snapshot["overlay_plan"]
            require(len(original["intents"]) == 3 and original["selected_intent"] == "initiate",
                    "Did not save the model's distinct build directions")
            alternate = original["intents"][1]
            require(alternate["purpose"] == "save_allies" and alternate["label_ru"] == "Спасать союзников" and original["intents"][0]["purchases"] != alternate["purchases"],
                    "Lost translations or alternate items")
            require(all(p["reason_ru"] for p in alternate["purchases"]), "Missing Russian purchase reasons")
            previous = {p["item"] for p in alternate["purchases"]}
            with closing(WebSocket(agent.port)) as ws:
                selected = ws.command("select_build_intent", {"match_id":match_id,"intent_id":alternate["id"]})
                require(selected["overlay_plan"]["purchases"] == alternate["purchases"] and len(model.contexts) == 1,
                        "Selecting an intent did not switch cached options immediately")
                with closing(WebSocket(agent.port)) as stale:
                    other = stale.command("select_build_intent", {"match_id": match_id+1, "intent_id": alternate["id"]})
                    require(other.get("error"), "An obsolete match was allowed to select a path")
                ws.send("refresh_overlay_plan", {"match_id": match_id})
                rerolled = ready(agent, previous)["overlay_plan"]
            require(model.contexts[1]["selected_intent"]["purpose"] == "save_allies", "Reroll lost selected direction")
            require(rerolled["selected_intent"] == alternate["id"] and rerolled["intents"][0] == original["intents"][0],
                    "Reroll overwrote a different direction")
            require(previous.isdisjoint(model.contexts[1]["eligible_purchases"]), "Reroll repeated item candidates")
            agent.stop(hard=True)
            agent.start()
            require(agent.ingest(sample(91, 23, 309))["match_id"] == match_id, "Lost match after restart")
            require(ready(agent)["overlay_plan"] == rerolled, "Reroll was not durable")
            require([c["choose_combo"] for c in model.contexts] == [True, False],
                    "Ticks or restart triggered another model call")
            # A queue-capable input can mark a target. Buying none of its parts
            # still leaves it visibly selected through the next reroll.
            mark = rerolled["purchases"][0]["item"]
            queued = sample(92, 23, 309)
            queued["player"]["quickbuy"] = ["item_" + mark]
            agent.ingest(queued)
            with closing(WebSocket(agent.port)) as ws:
                ws.send("refresh_overlay_plan", {"match_id":match_id})
                replaced = {p["item"] for p in rerolled["purchases"] if p["item"] != mark}
                refreshed = ready(agent, replaced)["overlay_plan"]
            require(any(p["item"] == mark for p in refreshed["purchases"]), "Queued target disappeared")
            require(model.contexts[-1]["retained_quickbuy"] == [mark], "Quickbuy was mistaken for ownership")
            # Start another public match. The fake model deliberately sneaks a
            # melee farming item and a late Midas into every answer.
            sniper = packet(match_id="9876543211", clock=1200)
            sniper["hero"]["name"] = "npc_dota_hero_sniper"
            sniper["player"].update(kills=15, deaths=0, quickbuy=["item_bfury", "item_hand_of_midas"])
            sniper["abilities"] = {"ability0":{"name":"sniper_shrapnel","level":4}}
            sniper_id = agent.ingest(sniper)["match_id"]
            combo = ["sniper_shrapnel"]
            rejected = {"bfury", "hand_of_midas"}
            plan = ready(agent, rejected, combo)["overlay_plan"]
            initial = model.contexts[-1]
            require(initial["hero"] == "sniper" and not initial["hero_attack"]["battle_fury_cleave_suitable"],
                    "Missing ranged-attack facts on a new match")
            require(initial["match_economy"]["game_minute"] == 20 and rejected.isdisjoint(initial["eligible_purchases"]),
                    "Mechanically unsuitable items entered candidate list")
            require(all(rejected.isdisjoint(p["item"] for p in branch["purchases"]) for branch in plan["intents"]),
                    "An inactive branch accepted a rejected item")
            with closing(WebSocket(agent.port)) as ws:
                ws.send("refresh_overlay_plan", {"match_id":sniper_id})
                ready(agent, rejected | {p["item"] for p in plan["purchases"]}, combo)
            require(rejected.isdisjoint(model.contexts[-1]["eligible_purchases"]), "Reroll lost its game context")
            live_before = agent.http("/health")[1]["overlay_plan"]
            count = len(model.contexts)
            with closing(WebSocket(agent.port)) as ws:
                early = ws.command("seek_match", {"match_id": match_id, "clock_seconds": 75})["selected"]
                require(not (early["replay"]["recorded"] or {}).get("purchases"),
                        "The planner's response was backdated to an earlier packet")
                detail = ws.command("seek_match", {"match_id": match_id, "clock_seconds": 91})["selected"]
                require(detail["replay"]["recorded"] == rerolled, "Lost the observed historical build")
                require(len(model.contexts) == count, "Seeking ran the model automatically")
                req = {"match_id": match_id, "request_id": str(uuid.uuid4()),
                       "cursor": {"packet_id": detail["packet_id"], "requested_clock": 91}}
                ws.send("simulate_overlay", req)
                while True:
                    answer = ws.receive()
                    result = answer.get("replay_run")
                    if result and result["request_id"] == req["request_id"] and not result["pending"]:
                        require(not result["error"] and result["plan"]["purchases"], f"Replay failed: {result}")
                        break
                require(model.contexts[-1]["hero"] == "enigma" and len(model.contexts) == count+1,
                        "Archive simulation used the live hero or called the model twice")
                require(agent.http("/health")[1]["overlay_plan"] == live_before,
                        "Simulation changed the current match plan")
            agent.stop()
            agent.start()
            with closing(WebSocket(agent.port)) as ws:
                restored = ws.command("seek_match", {"match_id": match_id, "clock_seconds": 91})["selected"]
                require(restored["replay"]["recorded"] == rerolled and restored["replay"]["simulated"] == result["plan"],
                        "Restart mixed or lost recorded and simulated decisions")
                ws.send("simulate_overlay", req)
                while True:
                    saved = ws.receive().get("replay_run")
                    if saved and not saved["pending"]:
                        require(not saved["error"] and len(model.contexts) == count+1,
                                "Reconnecting the request triggered a second model call")
                        break
            check_weaver(agent, model)
            agent.stop()
            print("PASS: live and archived plans, manual AI replay, Weaver opening and legacy combo recovery.")
        finally:
            model.close()
            agent.stop(hard=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=Path("target/release/dk2b.exe"))
    run(parser.parse_args().binary)

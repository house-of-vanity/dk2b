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
          "bfury": 4100, "hand_of_midas": 2200, "boots":500, "mithril_hammer":1600,
          "maelstrom":2950,"mjollnir":5500,"hydras_breath":5900}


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
                             "reason_ru": "Займите позицию для применения заклинания.", "cost": 1,
                             "upgrade_from":[], "evidence":[key]}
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


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-self-") as directory:
        agent = Agent(binary.resolve(), Path(directory))
        model = Planner()
        try:
            knowledge = agent.data / "knowledge"
            knowledge.mkdir()
            for kind, data in {
                "items": {key:{"dname":key.replace("_"," ").title(),"cost":price} for key,price in PRICES.items()},
                "abilities": {key:{"mc":[cost]} for key,cost in zip(COMBO,(65,300))},
            }.items():
                (knowledge / f"{kind}.json").write_text(json.dumps(data),encoding="utf-8")
            config=json.loads((agent.data / "config.json").read_text(encoding="utf-8"))
            config["ai"].update(enabled=True,base_url=f"http://127.0.0.1:{model.http.server_port}/v1")
            (agent.data / "config.json").write_text(json.dumps(config),encoding="utf-8")
            agent.start()
            current=sample(0,0,0)
            current["items"]={}
            match_id=agent.ingest(current)["match_id"]
            time.sleep(0.2)
            require(not model.contexts,"Empty opening inventory started the model")
            initial=agent.http("/health")[1]["overlay_plan"]
            require(initial["selected_intent"]=="self" and not initial["purchases"],"Self is not the default")
            require({"attack_damage","spell_damage","physical_defense","magic_defense","save_allies"}.issubset(i["id"] for i in initial["intents"]),"Missing problem focuses")
            with closing(WebSocket(agent.port)) as ws:
                ws.send("refresh_overlay_plan",{"match_id":match_id})
                require(model.started.wait(8),"Manual refresh did not bypass the opening wait")
                current["map"]["clock_time"]=10
                agent.ingest(current)
                require(agent.counts()[1]>=2,"Recording stalled while model was busy")
                model.release.set()
                first=ready(agent)["overlay_plan"]
                require(first["recommendations_started"],"Successful recommendation did not latch")
                require(model.contexts[0]["selected_intent"]["purpose"]=="self","Wrong default focus")
                require("item_reference" in model.contexts[0] and "game_reference" in model.contexts[0],"No grounded game facts")
                ws.command("set_recommendations_visible",False)
                calls=len(model.contexts)
                current["items"]={"slot0":{"name":"item_boots","purchaser":0},"slot1":{"name":"item_mithril_hammer","purchaser":0}}
                for clock in [60,120,180]:
                    current["map"]["clock_time"]=clock
                    agent.ingest(current)
                time.sleep(0.2)
                require(len(model.contexts)==calls,"Collapsed suggestions started AI work")
                old=agent.http("/health")[1]["overlay_plan"]["purchases"]
                require(old==first["purchases"],"Collapse discarded the saved purchases")
                ws.command("set_recommendations_visible",True)
                ready(agent)
                require(len(model.contexts)==calls+1,"Reopening did not refresh")
                require({"boots","mithril_hammer"}.issubset(model.contexts[-1]["items"]),"purchaser provenance hid physically owned items")
                current["items"]["slot2"]={"name":"item_hydras_breath"}
                current["map"]["clock_time"]=240
                agent.ingest(current)
                ready(agent)
                require(len(model.contexts)==calls+2,"Independent purchases failed to refresh Self")
                ws.command("select_build_intent",{"match_id":match_id,"intent_id":"attack_damage"})
                ready(agent)
                require(model.contexts[-1]["selected_intent"]["purpose"]=="attack_damage","Physical damage focus unreachable")
                ws.send("seek_match",{"match_id":match_id,"clock_seconds":240})
                detail=None
                while detail is None:
                    message=ws.receive()
                    require(not message.get("error"),f"Seek failed: {message.get("error")}")
                    detail=message.get("selected")
                request={"match_id":match_id,"request_id":str(uuid.uuid4()),"cursor":{"packet_id":detail["packet_id"],"requested_clock":240}}
                ws.send("simulate_overlay",request)
                while True:
                    result=ws.receive().get("replay_run")
                    if result and result["request_id"]==request["request_id"] and not result["pending"]:
                        require(not result["error"] and result["plan"]["purchases"],f"Replay failed: {result}")
                        break
            with closing(sqlite3.connect(agent.db_path)) as db:
                require(db.execute("SELECT count(*) FROM match_references WHERE match_id=?",(match_id,)).fetchone()[0]==1,"No durable match reference")
                digest=json.loads(db.execute("SELECT bundle FROM match_references WHERE match_id=?",(match_id,)).fetchone()[0])["digest"]
            agent.stop()
            (agent.data / "ui.json").write_text(json.dumps({"shop_expanded":False}),encoding="utf-8")
            agent.start()
            calls=len(model.contexts)
            current["map"]["clock_time"]=300
            current["items"]["slot3"]={"name":"item_maelstrom"}
            agent.ingest(current)
            time.sleep(0.2)
            require(len(model.contexts)==calls,"Restart lost the collapsed preference")
            with closing(WebSocket(agent.port)) as ws:
                ws.command("set_recommendations_visible",True)
                ready(agent)
            with closing(sqlite3.connect(agent.db_path)) as db:
                restored=json.loads(db.execute("SELECT bundle FROM match_references WHERE match_id=?",(match_id,)).fetchone()[0])
                require(restored["digest"]==digest,"Restart changed the match reference")
            agent.stop()
            print("PASS: Self gating, manual refresh, physical possessions, collapse/resume, independent purchases and pinned replay.")
        finally:
            model.close()
            agent.stop(hard=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=Path("target/release/dk2b.exe"))
    run(parser.parse_args().binary)

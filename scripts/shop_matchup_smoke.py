"""Verify item advice for a recorded Sniper match using only a local model fixture."""
import argparse
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
import threading

from ai_smoke import wait_until
from smoke import Agent, WebSocket, packet, require


CANDIDATES = {
    "attack_damage": ["bfury", "hand_of_midas", "desolator", "greater_crit", "butterfly", "hurricane_pike"],
    "spell_damage": ["monkey_king_bar", "kaya", "aether_lens", "octarine_core", "ultimate_scepter", "ethereal_blade"],
    "survive": ["black_king_bar", "sphere", "satanic", "manta", "heart", "force_staff"],
    "control": ["rod_of_atos", "orchid", "cyclone", "gungir"],
}


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        data = json.loads(body["messages"][-1]["content"])
        self.server.contexts.append(data)
        selected = data.get("selected_intent")
        def picks(purpose):
            return [{"item": name, "reason": "Use the next power spike.",
                     "reason_ru": "Использовать ближайший момент усиления."}
                    for name in CANDIDATES[purpose]]
        if selected:
            purpose = selected.get("purpose") or selected["id"]
            answer = {"purchases": picks(purpose)}
        else:
            answer = {"combo": ["sniper_shrapnel"],
                      "intents": [{"purpose": purpose, "purchases": picks(purpose)}
                                  for purpose in CANDIDATES]}
        payload = json.dumps({"choices": [{"message": {"role": "assistant", "content": json.dumps(answer)}}]}).encode()
        self.server.calls += 1
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def sample(clock, kills, reveal=False):
    data = packet(clock=clock)
    data["hero"].update(name="npc_dota_hero_sniper", level=18)
    data["abilities"] = {"ability0": {"name": "sniper_shrapnel", "level": 4, "can_cast": True}}
    data["items"] = {"slot0": {"name": "item_power_treads"}, "slot1": {"name": "item_maelstrom"}}
    data["player"].update(kills=kills, deaths=0, gpm=599, net_worth=12000)
    data["map"].update(radiant_score=kills + 5, dire_score=8, game_mode=1)
    if reveal:
        data["minimap"] = {"unit7": {"team": 3, "image": "minimap_enemyicon",
                                     "unitname": "npc_dota_hero_phantom_assassin"}}
    return data


def scoreboard(clock, scores):
    data = sample(clock, 15)
    data["hero"]["team3"] = {}
    data["player"]["team3"] = {}
    for index, (hero, kills, deaths) in enumerate(scores):
        slot = f"player{5 + index}"
        data["hero"]["team3"][slot] = {"name": f"npc_dota_hero_{hero}"}
        data["player"]["team3"][slot] = {"team_name": "dire", "kills": kills, "deaths": deaths}
    return data


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-shop-") as directory:
        agent = Agent(binary.resolve(), Path(directory))
        model = ThreadingHTTPServer(("127.0.0.1", 0), Model)
        model.calls = 0
        model.contexts = []
        worker = threading.Thread(target=model.serve_forever, daemon=True)
        worker.start()
        def plan_when(predicate):
            def inspect():
                plan = agent.http("/health")[1].get("overlay_plan") or {}
                require(not plan.get("error"), str(plan.get("error")))
                if plan.get("intents") and not plan["generating"] and predicate(plan):
                    return plan
            return wait_until(inspect, "expected shopping plan", 15)
        def items(plan):
            return {pick["item"] for pick in plan["purchases"]}
        try:
            catalog = agent.data / "knowledge"
            catalog.mkdir()
            ids = {item for options in CANDIDATES.values() for item in options} | {"dust", "ward_sentry", "nullifier", "sheepstick"}
            entries = {key: {"dname": key, "cost": 3000} for key in ids}
            spells = {"sniper_shrapnel": {"mc": 75}, "mirana_leap": {"dname": "Leap",
                      "desc": "Mirana leaps forward to escape."}}
            for key, value in {"items": entries, "abilities": spells}.items():
                (catalog / f"{key}.json").write_text(json.dumps(value), encoding="utf-8")
            config_path = agent.data / "config.json"
            config = json.loads(config_path.read_text(encoding="utf-8"))
            config["ai"].update(enabled=True, base_url=f"http://127.0.0.1:{model.server_port}/v1")
            config_path.write_text(json.dumps(config), encoding="utf-8")
            agent.start()
            match_id = agent.ingest(sample(11 * 60, 3))["match_id"]
            early = plan_when(lambda p: p["selected_intent"] == "attack_damage")
            require("bfury" not in items(early), "Accepted ranged Battle Fury from the model")
            agent.ingest(sample(20 * 60, 15, reveal=True))
            attack = plan_when(lambda p: "monkey_king_bar" in items(p) and "hand_of_midas" not in items(p))
            require(all(not (items(branch) & {"bfury", "hand_of_midas"}) for branch in attack["intents"]),
                    "Restorable branches retained ineligible items")
            agent.ingest(sample(20 * 60 + 1, 15))
            with closing(WebSocket(agent.port)) as ws:
                ws.command("select_build_intent", {"match_id": match_id, "intent_id": "spell_damage"})
            magic = plan_when(lambda p: p["selected_intent"] == "spell_damage")
            require("monkey_king_bar" not in items(magic) and len(items(magic)) >= 2, "Spell build recommended MKB")
            agent.stop(hard=True)
            agent.start()
            agent.ingest(sample(20 * 60 + 5, 15))
            with closing(WebSocket(agent.port)) as ws:
                ws.command("select_build_intent", {"match_id": match_id, "intent_id": "attack_damage"})
            restored = plan_when(lambda p: p["selected_intent"] == "attack_damage")
            require("monkey_king_bar" in items(restored) and "hand_of_midas" not in items(restored),
                    "Lost matchup/timing after reconnect")
            before = model.calls
            def counters(names, foe):
                return lambda plan: any(pick["item"] in names and foe in pick["reason_ru"]
                                        for pick in plan["purchases"])
            agent.ingest(scoreboard(1250, [("phantom_assassin", 0, 8), ("riki", 9, 1)]))
            strong_riki = plan_when(counters({"dust", "ward_sentry"}, "Riki"))
            require("monkey_king_bar" not in items(strong_riki), "Fed Riki lost priority to 0/8 Phantom Assassin")
            agent.ingest(scoreboard(1600, [("phantom_assassin", 1, 12), ("riki", 9, 16), ("necrolyte", 12, 1)]))
            plan_when(counters({"nullifier"}, "Necrophos"))
            agent.ingest(scoreboard(1900, [("windrunner", 15, 0), ("riki", 9, 17), ("necrolyte", 12, 18)]))
            plan_when(counters({"monkey_king_bar"}, "Windrun"))
            agent.ingest(scoreboard(1910, [("queenofpain", 12, 1)]))
            with closing(WebSocket(agent.port)) as ws:
                ws.command("select_build_intent", {"match_id": match_id, "intent_id": "control"})
            plan_when(counters({"sheepstick"}, "Blink"))
            require(model.calls == before, "Reordering known threats unnecessarily called the model")
            agent.ingest(scoreboard(1980, [("mirana", 5, 1)]))
            wait_until(lambda: model.calls == before + 1, "background review of newly observed Mirana")
            context = model.contexts[-1]
            require(context["selected_intent"]["purpose"] == "control" and not context["choose_combo"],
                    "Learning a new opponent reset the player's build or combo")
            require("Leap" in str(context["enemy_reference"].get("mirana")), "Background model lacked Mirana's escape")
            plan_when(lambda p: p["selected_intent"] == "control")
            agent.ingest(sample(1985, 15))
            plan_when(lambda p: p["selected_intent"] == "control")
            require(model.calls == before + 1, "Repeated observation triggered extra inference")
            print("PASS: Sniper at 20:00, four counter mechanics, K/D priority, preserved builds and background review")
        finally:
            agent.stop(hard=True)
            model.shutdown()
            model.server_close()
            worker.join(5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    run(parser.parse_args().binary)

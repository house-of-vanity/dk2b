"""Serve synthetic report data to the real WASM browser smoke; no PostgreSQL or user data."""
import argparse
import functools
import http.server
import json
from pathlib import Path
import subprocess
import threading
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
ID = "00000000-0000-0000-0000-000000000001"
CLOCKS = [0, 30, 60, 90, 120]
raw = {
    "map": {"clock_time": 60, "radiant_score": 8, "dire_score": 3},
    "hero": {"name": "npc_dota_hero_sniper", "level": 7, "alive": True, "health": 650,
             "max_health": 800, "mana": 300, "max_mana": 450, "xpos": 0, "ypos": 0},
    "player": {"team_name": "radiant", "team_slot": 0, "kills": 4, "deaths": 1,
               "assists": 2, "gold": 700, "gpm": 450, "xpm": 600},
    "abilities": {"ability0": {"name": "sniper_shrapnel", "level": 3, "cooldown": 8}},
    "items": {"slot0": {"name": "item_blink"}}
}
summary = {"dota_match_id": "42", "hero": "sniper", "mode": "fixture",
           "result": "Win", "first_seen": 0, "last_seen": 120000}
timeline = {"heroes": ["sniper", None, None, None, None, "axe", None, None, None, None],
            "events": [], "notes": [], "tavern": []}
manifest = {"game_id": "dota2", "version": 1, "id": ID, "agent_version": "test",
            "nickname": "Test", "comment": "Synthetic report", "created_ms": 0,
            "summary": summary, "cursor": {"packet_id": 3, "requested_clock": 60},
            "packets": [{"id": i+1, "session_id": 1, "received_ms": t*1000, "clock": t,
                         "raw": None} for i, t in enumerate(CLOCKS)],
            "plans": [], "teammates": [], "chat": None, "timeline": timeline}
index = {"version": 1,
         "activity": {"route": [{"clock": 20, "x": 100, "y": 0, "alive": True,
                                "death": False, "connected": False},
                               {"clock": 40, "x": 200, "y": 100, "alive": True,
                                "death": False, "connected": True}],
                      "zones": [{"zone": "mid", "seconds": 20}],
                      "zone_history": [{"zone": "mid", "until": 40, "seconds": 20}],
                      "presence": [{"x": 0, "y": 0, "until": 40, "seconds": 20}],
                      "items": [{"clock": 30, "item": "blink"}]},
         "deaths": {"deaths": []},
         "graphs": [{"clock": t, "gpm": 400+t, "xpm": 500+t, "gold": 100+t*2,
                     "radiant_kills": i*2, "dire_kills": i, "kill_lead": i}
                    for i,t in enumerate(CLOCKS)],
         "recommendations": {"entries": [{"id": 1, "packet_id": 2, "clock": 30,
                                          "intent": "attack_damage",
                                          "purchases": [{"item": "blink", "reason": "Fixture", "cost": 2250}]}], "omitted": 0}}

class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_): pass

    def do_GET(self):
        path = urlsplit(self.path).path
        prefix = f"/api/reports/{ID}"
        if path == "/api/reports":
            result = [{"id": ID, "hero": "sniper", "nickname": "Test",
                       "comment": "Fixture", "requested_clock": 60}]
        elif path == prefix:
            result = manifest
        elif path == prefix+"/review":
            result = index
        elif path == prefix+"/chat":
            result = []
        elif path.startswith(prefix+"/packets/"):
            pid = int(path.rsplit("/", 1)[-1])
            result = {"id": pid, "raw": {**raw, "map": {**raw["map"], "clock_time": CLOCKS[pid-1]}}, "teammates": []}
        elif path == "/api/reference":
            result = {"heroes": {"1": {"name": "npc_dota_hero_sniper", "localized_name": "Sniper", "base_agi": 27}},
                      "items": {"blink": {"dname": "Blink Dagger"}}, "abilities": {}}
        elif path == "/api/ai/defaults":
            result = {"provider": "", "model": "", "base_url": "", "api_key": ""}
        elif path == "/api/status":
            result = {"endpoint_id": "fixture", "format": 1}
        elif path == "/api/games":
            result = [{"id": "dota2", "name": "Dota 2", "format": 1}]
        else:
            return super().do_GET()
        body = json.dumps(result).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--web-dir", type=Path, default=ROOT/"target/reports-web")
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=str(args.web_dir))) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            cmd = ["node", str(ROOT/"rust/reports-web/browser_smoke.mjs"), "--url",
                   f"http://127.0.0.1:{server.server_port}/#{ID}", "--hero", "sniper",
                   "--packet-id", "3", "--clock", "60"]
            if args.screenshots:
                args.screenshots.mkdir(parents=True,exist_ok=True)
                cmd += ["--screenshots", str(args.screenshots)]
            subprocess.run(cmd, check=True)
        finally:
            server.shutdown()

if __name__ == "__main__":
    main()

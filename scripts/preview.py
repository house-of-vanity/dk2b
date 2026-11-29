"""Launch an isolated UI preview with synthetic data; never launch Dota or touch its config."""
import json
import os
from pathlib import Path
import socket
import subprocess
import time
import urllib.request
import argparse

urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))

root = Path(__file__).resolve().parents[1]
directory = root / "target" / "preview"
directory.mkdir(parents=True, exist_ok=True)
fake_dota = directory / "fake-dota"
(fake_dota / "game/dota/cfg").mkdir(parents=True, exist_ok=True)
fake_steam = directory / "fake-steam"
(fake_steam / "config").mkdir(parents=True, exist_ok=True)
steam = "76561198000000000"
(fake_steam / "config/loginusers.vdf").write_text(f'"users" {{ "{steam}" {{ "MostRecent" "1" }} }}')
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = sock.getsockname()[1]
config = {"port": port, "token": "isolated-preview-token", "ai": {"enabled": False, "base_url": "http://127.0.0.1:1234/v1", "model": "", "api_key": ""}}
(directory / "config.json").write_text(json.dumps(config))
environment = {**os.environ, "DOKA_UI_PREVIEW": "1", "DOKA_DOTA_DIR": str(fake_dota), "DOKA_STEAM_DIR": str(fake_steam)}
parser=argparse.ArgumentParser()
parser.add_argument("--binary",type=Path,default=root / "target/release/dk2b.exe")
parser.add_argument("--ui-proof",action="store_true")
args=parser.parse_args()
binary=args.binary.resolve()
process = subprocess.Popen([str(binary), "--data-dir", str(directory)]+(["--ui-proof"] if args.ui_proof else []), env=environment, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
url = f"http://127.0.0.1:{port}"
for _ in range(100):
    try:
        request = urllib.request.Request(url + "/health", headers={"Authorization": "Bearer isolated-preview-token"})
        urllib.request.urlopen(request, timeout=1).close()
        break
    except OSError:
        time.sleep(0.1)
else:
    raise RuntimeError("Preview daemon did not start")
for match, hero, winner, clock in [("9000000001", "axe", "radiant", 1890), ("9000000002", "crystal_maiden", "none", 832)]:
    packet = {
        "auth": {"token": config["token"]}, "provider": {"appid": 570, "steamid": steam, "timestamp": int(time.time())},
        "map": {"name": "start", "matchid": match, "clock_time": clock, "game_mode": 23,
                "game_state": "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS", "win_team": winner,
                "radiant_score": 21, "dire_score": 17, "daytime": True},
        "player": {"steamid": steam, "activity": "playing", "team_name": "radiant", "kills": 3, "deaths": 2, "assists": 12, "gold": 1540, "gpm": 410, "xpm": 500, "last_hits": 55, "denies": 2},
        "hero": {"name": f"npc_dota_hero_{hero}", "level": 14, "health": 890, "max_health": 1400, "mana": 430, "max_mana": 800, "alive": True},
        "items": {"slot0": {"name": "item_blink", "cooldown": 0}, "slot1": {"name": "item_tranquil_boots", "cooldown": 0}},
        "abilities": {"ability0": {"name": "crystal_maiden_crystal_nova", "level": 4, "cooldown": 3}},
    }
    for _ in range(3):
        request = urllib.request.Request(url + "/gsi", json.dumps(packet).encode(), {"Content-Type": "application/json"})
        with urllib.request.urlopen(request) as response:
            assert json.load(response)["saved"]
print(json.dumps({"ui_pid": process.pid, "port": port, "data_dir": str(directory)}))

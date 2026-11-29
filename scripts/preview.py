"""Launch an isolated UI preview with synthetic data; never launch Dota or touch its config."""
import json
import os
from pathlib import Path
import socket
import subprocess
import time
import urllib.request
import argparse
import shutil
import tempfile

urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))

root = Path(__file__).resolve().parents[1]
directory = root / "target" / "preview"
directory.mkdir(parents=True, exist_ok=True)
parser=argparse.ArgumentParser()
parser.add_argument("--binary",type=Path,default=root / "target/release/dk2b.exe")
parser.add_argument("--ui-proof",action="store_true")
parser.add_argument("--showcase", action="store_true", help="Interactive Russian desktop demo with a local sample AI provider")
args=parser.parse_args()
if args.showcase:
    cache = directory
    directory = Path(tempfile.mkdtemp(prefix="showcase-", dir=cache))
    for asset in ("icons", "knowledge"):
        if (cache / asset).is_dir():
            shutil.copytree(cache / asset, directory / asset)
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
if args.showcase:
    from showcase import DemoProvider
    provider = DemoProvider()
    config.update(language="ru", ai={"enabled": True, "base_url": provider.url, "model": "dk2b-demo", "tools_enabled": False})
(directory / "config.json").write_text(json.dumps(config))
environment = {**os.environ, "DOKA_UI_PREVIEW": "1", "DOKA_DOTA_DIR": str(fake_dota), "DOKA_STEAM_DIR": str(fake_steam)}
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
matches = [("9000000001", "axe", "radiant", 1890), ("9000000002", "crystal_maiden", "none", 832)]
if args.showcase:
    matches.insert(1, ("9000000003", "sniper", "dire", 2152))
for match, hero, winner, clock in matches:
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
    if args.showcase:
        spells = {"axe": ["axe_berserkers_call", "axe_battle_hunger"],
                  "sniper": ["sniper_shrapnel", "sniper_headshot"],
                  "crystal_maiden": ["crystal_maiden_crystal_nova", "crystal_maiden_frostbite", "crystal_maiden_brilliance_aura", "crystal_maiden_freezing_field"]}
        packet["abilities"] = {f"ability{i}": {"name": name, "level": 2 if i == 3 else 4, "can_cast": i != 2, "passive": i == 2, "ultimate": i == 3} for i, name in enumerate(spells[hero])}
    for sample in range(3):
        packet["map"]["clock_time"] = clock - (2 - sample) * 40

        request = urllib.request.Request(url + "/gsi", json.dumps(packet).encode(), {"Content-Type": "application/json"})
        with urllib.request.urlopen(request) as response:
            assert json.load(response)["saved"]
print(json.dumps({"ui_pid": process.pid, "port": port, "data_dir": str(directory)}), flush=True)
if args.showcase:
    from showcase import keep_playing
    keep_playing(process, port, config["token"], packet, provider)

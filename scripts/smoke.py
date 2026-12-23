#!/usr/bin/env python3
"""End-to-end recorder proof using only Python's standard library.

Runs the built agent against an isolated fake Steam/Dota installation, never Dota.
All databases/configs live in a TemporaryDirectory and are removed afterwards.
"""
from __future__ import annotations

import argparse
import base64
from contextlib import closing
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import socket
import sqlite3
import struct
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request

urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))


TOKEN = "smoke-only-secret-never-production"
STEAM_ID = "76561198000000000"


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def unused_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class WebSocket:
    """Minimal RFC6455 JSON client; masks frames and answers server pings."""

    def __init__(self, port, token=TOKEN, origin=None):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=5)
        self.sock.settimeout(5)
        self.buffer = b""
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        headers = [
            "GET /api/ws HTTP/1.1", f"Host: 127.0.0.1:{port}",
            "Upgrade: websocket", "Connection: Upgrade", "Sec-WebSocket-Version: 13",
            f"Sec-WebSocket-Key: {key}", f"Authorization: Bearer {token}",
        ]
        if origin:
            headers.append(f"Origin: {origin}")
        self.sock.sendall(("\r\n".join(headers) + "\r\n\r\n").encode("ascii"))
        try:
            response = b""
            while b"\r\n\r\n" not in response:
                chunk = self.sock.recv(4096)
                require(chunk, "WebSocket handshake connection closed")
                response += chunk
            header, self.buffer = response.split(b"\r\n\r\n", 1)
            lines = header.decode("ascii").split("\r\n")
            self.status = int(lines[0].split()[1])
            require(self.status == 101, f"WebSocket handshake HTTP {self.status}")
            fields = dict(line.split(": ", 1) for line in lines[1:] if ": " in line)
            expected = base64.b64encode(hashlib.sha1(
                (key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")
            ).digest()).decode("ascii")
            require(fields.get("sec-websocket-accept", fields.get("Sec-WebSocket-Accept")) == expected,
                    "WebSocket accept hash mismatch")
        except BaseException:
            self.sock.close()
            raise

    def read_exact(self, size):
        while len(self.buffer) < size:
            chunk = self.sock.recv(max(4096, size - len(self.buffer)))
            require(chunk, "WebSocket closed before complete frame")
            self.buffer += chunk
        data, self.buffer = self.buffer[:size], self.buffer[size:]
        return data

    def frame(self, opcode, payload):
        mask = os.urandom(4)
        length = len(payload)
        if length < 126:
            header = bytes([0x80 | opcode, 0x80 | length])
        elif length < 65536:
            header = bytes([0x80 | opcode, 0x80 | 126]) + struct.pack("!H", length)
        else:
            header = bytes([0x80 | opcode, 0x80 | 127]) + struct.pack("!Q", length)
        masked = bytes(byte ^ mask[index % 4] for index, byte in enumerate(payload))
        self.sock.sendall(header + mask + masked)

    def send(self, command, data=None):
        message = {"command": command}
        if data is not None:
            message["data"] = data
        self.frame(1, json.dumps(message).encode("utf-8"))

    def receive(self):
        fragments = b""
        while True:
            first, second = self.read_exact(2)
            length = second & 127
            if length == 126:
                length = struct.unpack("!H", self.read_exact(2))[0]
            elif length == 127:
                length = struct.unpack("!Q", self.read_exact(8))[0]
            require(length <= 32 * 1024 * 1024, "Unexpectedly large server frame")
            mask = self.read_exact(4) if second & 128 else None
            payload = self.read_exact(length)
            if mask:
                payload = bytes(byte ^ mask[index % 4] for index, byte in enumerate(payload))
            opcode = first & 15
            if opcode == 9:
                self.frame(10, payload)
                continue
            if opcode == 8:
                raise AssertionError("Server closed WebSocket unexpectedly")
            if opcode in (0, 1):
                fragments += payload
                if first & 128:
                    return json.loads(fragments)

    def command(self, command, data=None):
        self.send(command, data)
        return self.receive()

    def close(self):
        try:
            self.frame(8, struct.pack("!H", 1000))
        except OSError:
            pass
        self.sock.close()


class Agent:
    def __init__(self, binary, root):
        self.binary = binary
        self.root = root
        self.data = root / "data"
        self.data.mkdir()
        self.port = unused_port()
        self.process = None
        self.env = os.environ.copy()
        fake_dota = root / "fake Dota installation"
        (fake_dota / "game/dota/cfg").mkdir(parents=True)
        fake_steam = root / "fake Steam installation"
        (fake_steam / "config").mkdir(parents=True)
        (fake_steam / "config/loginusers.vdf").write_text(
            f'"users" {{ "{STEAM_ID}" {{ "MostRecent" "1" "Timestamp" "999" }} }}',
            encoding="utf-8",
        )
        self.env.update(DOKA_DOTA_DIR=str(fake_dota), DOKA_STEAM_DIR=str(fake_steam),
                        DOKA_DATA_DIR=str(self.data))
        (self.data / "config.json").write_text(json.dumps({
            "port": self.port, "token": TOKEN,
            "ai": {"enabled": False, "base_url": "http://127.0.0.1:1/v1",
                   "model": "smoke", "api_key": ""},
        }), encoding="utf-8")

    @property
    def db_path(self):
        return self.data / "matches.sqlite3"

    def start(self):
        flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
        self.process = subprocess.Popen(
            [str(self.binary), "--daemon", "--data-dir", str(self.data)],
            env=self.env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, creationflags=flags,
        )
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise AssertionError(f"Daemon exited during startup ({self.process.returncode})")
            try:
                status, body = self.http("/health")
                if status == 200 and isinstance(body, dict):
                    return body
            except (OSError, urllib.error.URLError):
                pass
            time.sleep(0.1)
        raise AssertionError("Daemon did not start within 20 seconds")

    def stop(self, hard=False):
        if self.process is None or self.process.poll() is not None:
            return
        if not hard:
            try:
                ws = WebSocket(self.port)
                ws.send("shutdown")
                ws.close()
                self.process.wait(timeout=10)
                require(self.process.returncode == 0, "Graceful shutdown failed")
                return
            except (OSError, AssertionError, subprocess.TimeoutExpired):
                self.process.kill()
                self.process.wait(timeout=10)
                raise
        self.process.kill()
        self.process.wait(timeout=10)

    def http(self, path, body=None, token=TOKEN, raw=None):
        data = raw if raw is not None else (
            json.dumps(body).encode("utf-8") if body is not None else None
        )
        headers = {"Content-Type": "application/json"}
        if token is not None:
            headers["Authorization"] = f"Bearer {token}"
        request = urllib.request.Request(f"http://127.0.0.1:{self.port}{path}",
                                         data=data, headers=headers)
        try:
            response = urllib.request.urlopen(request, timeout=10)
        except urllib.error.HTTPError as error:
            response = error
        with response:
            text = response.read().decode("utf-8")
            try:
                result = json.loads(text)
            except json.JSONDecodeError:
                result = text
            return response.status, result

    def ingest(self, packet, saved=True, expected=200):
        status, body = self.http("/gsi", body=packet)
        require(status == expected, f"GSI HTTP {status}, expected {expected}: {body}")
        if status == 200:
            require(body.get("saved") is saved, f"Unexpected GSI save result: {body}")
        return body

    def counts(self):
        with closing(sqlite3.connect(self.db_path, timeout=10)) as db:
            return tuple(db.execute(query).fetchone()[0] for query in (
                "SELECT COUNT(*) FROM matches", "SELECT COUNT(*) FROM gsi_packets",
                "SELECT COALESCE(SUM(packets),0) FROM matches",
            ))


def packet(match_id="9876543210", clock=60):
    return {
        "auth": {"token": TOKEN},
        "provider": {"appid": 570, "steamid": STEAM_ID, "timestamp": 1800000000 + clock},
        "map": {"matchid": match_id, "name": "start", "clock_time": clock,
                "game_state": "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS",
                "game_mode": 23, "lobby_type": 0, "win_team": "none"},
        "player": {"steamid": STEAM_ID, "activity": "playing", "team_name": "radiant",
                   "kills": 4, "deaths": 1, "assists": 7, "gold": 1000},
        "hero": {"name": "npc_dota_hero_axe", "level": 12, "health": 1200, "mana": 300},
        "future_data": {"version": 999, "text": "данные 🎮", "nested": [1, {"unknown": True}]},
        "previously": {"auth": {"token": "previous-secret"}, "future_previous": {"a": 1}},
        "added": {"auth": {"token": "added-secret"}, "future_added": {"b": 2}},
    }


class MockAi:
    """Loopback OpenAI-compatible fixture; never contacts an external model."""

    def __init__(self, reply=None):
        self.requests = []
        self.started = threading.Event()
        self.release = threading.Event()
        self.finished = threading.Event()
        owner = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_POST(self):
                length = int(self.headers.get("Content-Length", "0"))
                body = json.loads(self.rfile.read(length))
                owner.requests.append({"path": self.path, "authorization": self.headers.get("Authorization"),
                                       "body": body})
                index = len(owner.requests)
                owner.started.set()
                # The first response remains pending until the test has durably saved a GSI packet.
                time.sleep(0.5)
                owner.release.wait(timeout=10)
                message = reply(body, index) if reply else {
                    "role": "assistant", "content": f"smoke reply {index}"
                }
                result = json.dumps({"choices": [{"message": message}]}).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(result)))
                self.end_headers()
                self.wfile.write(result)
                owner.finished.set()

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.base_url = f"http://127.0.0.1:{self.server.server_port}/v1"

    def close(self):
        self.release.set()
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)


def await_ai_reply(ws, expected):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        snapshot = ws.receive()
        require(not snapshot.get("error"), f"AI request failed: {snapshot.get('error')}")
        jobs=snapshot.get("ai_requests",[])
        for job in jobs:
            require(job["status"] not in ("failed","interrupted","cancelled"), f"AI failed: {job.get('error')}")
            if job["status"]=="completed" and job["answer"]==expected:
                return
    raise AssertionError("AI reply timeout")


def run(binary):
    require(binary.is_file(), f"Build the release binary first: {binary}")
    with tempfile.TemporaryDirectory(prefix="doka2-buddy-smoke-") as temporary:
        agent = Agent(binary, Path(temporary))
        ws = None
        ai = None
        checks = []
        try:
            initial = agent.start()
            cached_icon = agent.data / "icons/heroes/smoke_fixture.png"
            cached_icon.parent.mkdir(parents=True, exist_ok=True)
            icon_bytes = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aN1UAAAAASUVORK5CYII=")
            cached_icon.write_bytes(icon_bytes)
            require(agent.http("/assets/heroes/smoke_fixture",token=None)[0] == 401, "Icon endpoint leaked without authentication")
            icon_request=urllib.request.Request(f"http://127.0.0.1:{agent.port}/assets/heroes/smoke_fixture",headers={"Authorization":f"Bearer {TOKEN}"})
            with urllib.request.urlopen(icon_request, timeout=5) as icon_response:
                require(icon_response.read() == icon_bytes and icon_response.headers["Content-Type"] == "image/png", "Cached icon did not round trip")
            require(agent.http("/assets/not_a_kind/fixture")[0] == 400, "Asset kind whitelist bypassed")
            checks.append("Authenticated icon cache serves offline; invalid kinds rejected")
            require(initial["health"]["recording"], "Recorder did not start enabled")
            require(agent.http("/health", token=None)[0] == 401, "Health leaked without auth")
            require(agent.http("/health", token="wrong")[0] == 401, "Wrong health token accepted")
            require(agent.http("/gsi", raw=b"{")[0] == 400, "Malformed JSON accepted")
            invalid = packet()
            invalid["auth"]["token"] = "wrong"
            agent.ingest(invalid, expected=403)
            checks.append("HTTP authentication and malformed input")

            for index in range(12):
                agent.ingest(packet(clock=index))
            require(agent.counts() == (1, 12, 12), "Repeated packets were dropped or miscounted")
            with closing(sqlite3.connect(agent.db_path)) as db:
                raw = db.execute("SELECT raw_json FROM gsi_packets ORDER BY id LIMIT 1").fetchone()[0]
                restored = json.loads(raw)
                require(restored["future_data"] == packet()["future_data"], "Unknown data not preserved")
                require(restored["previously"]["future_previous"] == {"a": 1}, "Previous data lost")
                require(restored["added"]["future_added"] == {"b": 2}, "Added data lost")
                require("auth" not in restored and "auth" not in restored["previously"]
                        and "auth" not in restored["added"], "Auth secrets persisted")
                require(TOKEN not in raw and "previous-secret" not in raw and "added-secret" not in raw,
                        "Auth token leaked into raw JSON")
            checks.append("Every packet durable; future fields preserved; auth redacted")

            excluded = []
            for section, key, value in (
                ("map", "name", "demo"),
                ("map", "customgamename", "overthrow"),
                ("map", "is_replay", True),
                ("map", "is_demo", True), ("map", "lobby_type", 1),
                ("map", "game_mode", 15), ("player", "activity", "spectating"),
                ("player", "steamid", "76561198000000001"),
            ):
                bad = packet()
                bad[section][key] = value
                excluded.append(bad)
            nested = packet()
            nested["player"] = {"team2": {"player0": nested["player"]}}
            excluded.append(nested)
            for bad in excluded:
                agent.ingest(bad, saved=False)
            require(agent.counts() == (1, 12, 12), "Excluded game polluted history")
            checks.append("Demo/custom/spectator/private filters")

            ws = WebSocket(agent.port)
            snapshot = ws.command("refresh")
            require(snapshot["health"]["saved"] == 12, "Socket save counter wrong")
            ws.command("set_dev_mode", True)
            paused = ws.command("set_recording", False)
            require(not paused["health"]["recording"], "Pause command ignored")
            agent.ingest(packet(), saved=False)
            require(agent.counts() == (1, 12, 12), "Paused packet persisted")
            resumed = ws.command("set_recording", True)
            require(resumed["health"]["recording"], "Resume command ignored")
            win = packet(clock=900)
            win["map"]["win_team"] = "radiant"
            agent.ingest(win)
            second = packet("9876543211", clock=10)
            second["hero"]["name"] = "npc_dota_hero_crystal_maiden"
            agent.ingest(second)
            # GSI may have queued unsolicited snapshots on the command socket.
            ws.close()
            ws = WebSocket(agent.port)
            snapshot = ws.command("refresh")
            require(len(snapshot["matches"]) == 2, "Socket history did not distinguish games")
            first = next(row for row in snapshot["matches"] if row["dota_match_id"] == "9876543210")
            require(first["result"] == "Win" and first["hero"] == "npc_dota_hero_axe"
                    and first["mode"] == "Turbo", "History summary interpretation failed")
            selected = ws.command("select_match", first["id"])["selected"]
            require(selected["summary"]["id"] == first["id"] and
                    selected["latest"]["map"]["clock_time"] == 900, "Selected wrong saved packet")
            checks.append("Authenticated socket pause/resume and saved-game selection")

            before_counts = agent.counts()
            before_saved = ws.command("refresh")["health"]["saved"]
            with closing(sqlite3.connect(agent.db_path, timeout=10)) as db:
                db.execute("CREATE TRIGGER smoke_disk_failure BEFORE INSERT ON gsi_packets "
                           "BEGIN SELECT RAISE(ABORT, 'simulated disk write failure'); END")
                db.commit()
            agent.ingest(packet("9876543212"), expected=503)
            require(agent.counts() == before_counts, "Failed write left partial match/counters")
            require(ws.command("refresh")["health"]["saved"] == before_saved,
                    "Failed write inflated health saved counter")
            with closing(sqlite3.connect(agent.db_path, timeout=10)) as db:
                db.execute("DROP TRIGGER smoke_disk_failure")
                db.commit()
            agent.ingest(second)
            require(agent.counts() == (2, 15, 15), "Recorder did not recover after failed write")
            checks.append("Storage failure returns 503 and rolls back transaction")

            ai = MockAi()
            ai_config = {"enabled": True, "base_url": ai.base_url, "model": "smoke-model", "api_key": ""}
            configured = ws.command("save_ai", ai_config)
            require(not configured.get("error"), f"AI config rejected: {configured.get('error')}")
            question = "Что купить моему герою сейчас?"
            pending = ws.command("ask_ai", {"question": question})
            require(not pending.get("error") and pending.get("ai_reply") is None,
                    "AI did not start as an independent pending request")
            require(ai.started.wait(timeout=5), "Local mock never received AI request")
            require(not ai.finished.is_set(), "AI fixture responded before independent-save check")
            during_ai = packet("9876543211", clock=11)
            during_ai["hero"]["name"] = "npc_dota_hero_crystal_maiden"
            agent.ingest(during_ai)
            require(agent.counts() == (2, 16, 16), "GSI did not save while AI response was pending")
            require(not ai.finished.is_set(), "AI fixture did not remain pending during GSI save")
            ai.release.set()
            await_ai_reply(ws, "smoke reply 1")
            request = ai.requests[0]
            require(request["path"] == "/v1/chat/completions", "Wrong OpenAI-compatible API path")
            require(request["authorization"] is None, "Blank API key sent an Authorization header")
            require(request["body"]["model"] == "smoke-model", "Configured model ignored")
            messages = request["body"]["messages"]
            require(messages[-1] == {"role": "user", "content": question}, "Russian question changed")
            snapshot_prompt = next(m["content"] for m in messages
                                   if m["role"] == "system" and " Snapshot: " in m["content"])
            context, _ = json.JSONDecoder().raw_decode(snapshot_prompt.split(" Snapshot: ", 1)[1])
            require(context["state"]["hero"]["name"] == second["hero"]["name"]
                    and context["state"]["map"]["matchid"] == second["map"]["matchid"]
                    and context["clock_seconds"] == second["map"]["clock_time"],
                    "AI did not receive the game state at question time")
            require(TOKEN not in json.dumps(request), "GSI secret leaked to AI request")
            followup = "А потом?"
            pending = ws.command("ask_ai", {"question": followup})
            require(not pending.get("error"), f"Follow-up failed: {pending.get('error')}")
            await_ai_reply(ws, "smoke reply 2")
            conversation = ai.requests[1]["body"]["messages"]
            dialogue = [m for m in conversation if m["role"] in ("user", "assistant")]
            require(dialogue == [
                {"role": "user", "content": f"[Previous snapshot, game clock 10 s] {question}"},
                {"role": "assistant", "content": "smoke reply 1"},
                {"role": "user", "content": followup},
            ], "Follow-up omitted prior user/assistant conversation")
            checks.append("Local OpenAI-compatible chat/history; recorder saves while AI pending")

            ws.close()
            ws = None
            with closing(sqlite3.connect(agent.db_path)) as db:
                active_session = db.execute("SELECT id FROM capture_sessions WHERE ended_at IS NULL").fetchone()[0]
            agent.stop(hard=True)
            restarted = agent.start()
            require(len(restarted["matches"]) == 2, "History missing after hard termination")
            persisted = json.loads((agent.data / "config.json").read_text(encoding="utf-8"))
            require(all(persisted["ai"][key] == value for key,value in ai_config.items()), "AI settings did not survive restart")
            with closing(sqlite3.connect(agent.db_path)) as db:
                old = db.execute("SELECT ended_at,close_reason FROM capture_sessions WHERE id=?",
                                 (active_session,)).fetchone()
                require(old[0] is not None and old[1] == "interrupted", "Crash session not marked interrupted")
            agent.ingest(second)
            require(agent.counts() == (2, 17, 17), "Restart duplicated game or lost durable packets")
            with closing(sqlite3.connect(agent.db_path)) as db:
                continued = db.execute("SELECT COUNT(*) FROM capture_sessions s JOIN matches m ON "
                                       "s.match_id=m.id WHERE m.dota_match_id='9876543211'").fetchone()[0]
                require(continued == 2, "Restart did not create a separate capture interval")
                require(db.execute("PRAGMA integrity_check").fetchone()[0] == "ok", "SQLite integrity failure")
            checks.append("Hard-stop recovery, same-game continuation and SQLite integrity")

            local = packet("0", clock=60)
            local["map"]["lobby_type"] = 1
            local["map"]["is_bot_game"] = True
            first_local = agent.ingest(local)["match_id"]
            local["map"]["clock_time"] = 70
            require(agent.ingest(local)["match_id"] == first_local, "Local game split on each packet")
            local["map"]["clock_time"] = 0
            second_local = agent.ingest(local)["match_id"]
            require(second_local != first_local, "Different local games merged under ID zero")
            with closing(sqlite3.connect(agent.db_path)) as db:
                rows = db.execute("SELECT dota_match_id,mode FROM matches WHERE id IN (?,?)", (first_local,second_local)).fetchall()
                require(len(rows) == 2 and all(r[0].startswith("local:") and r[1] == "Local bots / test" for r in rows), "Local game identity/label wrong")
                raw = json.loads(db.execute("SELECT raw_json FROM gsi_packets WHERE match_id=? ORDER BY id LIMIT 1", (first_local,)).fetchone()[0])
                require(raw["map"]["matchid"] == "0", "Synthetic ID overwrote original packet")
            require(agent.counts() == (4,20,20), "Local game packet counts wrong")
            checks.append("Local bot games accepted; separate synthetic IDs; raw match ID preserved")

            agent.stop()
            with closing(sqlite3.connect(agent.db_path)) as db:
                require(db.execute("SELECT COUNT(*) FROM capture_sessions WHERE ended_at IS NULL").fetchone()[0] == 0,
                        "Graceful shutdown left an open capture session")
            checks.append("Graceful shutdown closes capture intervals")
            print(json.dumps({"status": "PASS", "checks": checks, "matches": 4, "packets": 20,
                              "real_dota_started": False}, indent=2))
        finally:
            if ws is not None:
                ws.close()
            if agent.process is not None and agent.process.poll() is None:
                agent.stop(hard=True)
            if ai is not None:
                ai.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path,
                        default=Path(__file__).resolve().parents[1] / "target/release" /
                        ("dk2b.exe" if os.name == "nt" else "dk2b"))
    args = parser.parse_args()
    run(args.binary.resolve())

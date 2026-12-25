"""Exercise a real report upload, PostgreSQL persistence and exact snapshot review."""
import argparse
from contextlib import closing, contextmanager
import json
import os
from pathlib import Path
import secrets
import shutil
import sqlite3
import subprocess
import tempfile
import time
import urllib.request
import uuid

from smoke import Agent, MockAi, WebSocket, packet, require, unused_port

ROOT = Path(__file__).resolve().parents[1]
WINDOW_FLAGS = getattr(subprocess, "CREATE_NO_WINDOW", 0)
CLOCK = 173
ANALYST_QUESTION = "How much gold did I have at the flagged instant?"


def fixture_reply(body, index):
    if body["messages"][-1].get("content") == ANALYST_QUESTION:
        return {"role":"assistant","content":None,
                "tool_calls":[{"id":"compare-snapshot","type":"function","function":{
                    "name":"state_at","arguments":json.dumps({"clock_seconds":CLOCK + 13})}}]}
    return {"role":"assistant","content":f"smoke reply {index}"}


@contextmanager
def postgres(root, explicit_url, pg_bin):
    if explicit_url:
        yield explicit_url
        return
    folder = Path(pg_bin) if pg_bin else None

    def tool(name):
        exe = name + (".exe" if os.name == "nt" else "")
        if folder:
            return str(folder / exe)
        found = shutil.which(exe)
        if found:
            return found
        raise RuntimeError("Pass --pg-bin with the PostgreSQL binaries or --database-url for a test database")

    cluster = root / "pg"
    password = secrets.token_urlsafe(24)
    secret = root / "pg-password"
    secret.write_text(password, encoding="ascii")
    secret.chmod(0o600)
    port = unused_port()
    subprocess.run([tool("initdb"), "-D", str(cluster), "-U", "report_test",
                    "--encoding=UTF8", "--locale=C", "--auth=scram-sha-256", "--pwfile", str(secret)],
                   check=True, stdout=subprocess.DEVNULL, creationflags=WINDOW_FLAGS, timeout=90)
    secret.unlink()
    options = f"-h 127.0.0.1 -p {port}"
    if os.name != "nt":
        options += f" -k '{root}'"
    ctl = [tool("pg_ctl"), "-D", str(cluster), "-w", "-t", "30"]
    subprocess.run(ctl + ["-l", str(root / "postgres.log"), "-o", options, "start"],
                   check=True, stdout=subprocess.DEVNULL, creationflags=WINDOW_FLAGS)
    try:
        yield f"postgresql://report_test:{password}@127.0.0.1:{port}/postgres"
    finally:
        subprocess.run(ctl + ["-m", "fast", "stop"], check=True, stdout=subprocess.DEVNULL,
                       creationflags=WINDOW_FLAGS)


def http(base, path, body=None):
    data = None if body is None else json.dumps(body).encode("utf-8")
    request = urllib.request.Request(base + path, data=data, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=5) as response:
        raw = response.read()
    return json.loads(raw) if raw else None


class Collector:
    def __init__(self, args, root, database, model):
        self.binary = args.server.resolve()
        self.port = unused_port()
        self.base = f"http://127.0.0.1:{self.port}"
        self.directory = root / "receiver"
        self.directory.mkdir()
        knowledge = self.directory / "analysis" / "knowledge"
        knowledge.mkdir(parents=True)
        fixtures = {
            "heroes": {"1": {"name":"npc_dota_hero_sniper", "localized_name":"Sniper", "primary_attr":"agi", "attack_type":"Ranged", "base_agi":27}},
            "items": {"blink": {"dname":"Blink Dagger", "cost":2250, "cd":15, "abilities":[{"type":"active", "title":"Blink"}]}},
            "abilities": {"sniper_shrapnel": {"dname":"Shrapnel", "behavior":"Point Target", "mc":75, "cd":35}},
        }
        for kind, value in fixtures.items():
            (knowledge / (kind + ".json")).write_text(json.dumps(value), encoding="utf-8")
        self.env = {**os.environ, "DATABASE_URL": database,
                    "DK2B_REPORT_LISTEN": f"127.0.0.1:{self.port}",
                    "DK2B_REPORT_DATA_DIR": str(self.directory),
                    "DK2B_REPORT_WEB_DIR": str(args.web_dir.resolve()),
                    "DK2B_AI_PROVIDER": "openai", "DK2B_AI_BASE_URL": model.base_url,
                    "DK2B_AI_MODEL": "local-smoke", "DK2B_AI_API_KEY": ""}
        self.process = None

    def start(self):
        log = self.directory / "smoke.log"
        with log.open("ab") as output:
            self.process = subprocess.Popen([str(self.binary)], env=self.env, stdout=output, stderr=output,
                                            stdin=subprocess.DEVNULL, creationflags=WINDOW_FLAGS)
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError(log.read_text(encoding="utf-8", errors="replace")[-2400:])
            try:
                return http(self.base, "/api/status")["endpoint_id"]
            except (OSError, KeyError):
                time.sleep(.15)
        raise RuntimeError("Report collector did not become ready")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=8)


def wait_ws(ws, check):
    deadline = time.monotonic() + 120
    ws.sock.settimeout(120)
    while time.monotonic() < deadline:
        message = ws.receive()
        require(not message.get("error"), repr(message.get("error")))
        selected = check(message)
        if selected is not None:
            return selected
    raise RuntimeError("Timed out waiting for agent")


def submit(ws, draft):
    ws.send("send_report", draft)

    def finished(message):
        state = message.get("report_delivery") or {}
        if state.get("report_id") != draft["report_id"]:
            return None
        require(state["status"] != "failed", f"Unable to deliver report: {state.get('error')}")
        return True if state["status"] == "sent" else None

    return wait_ws(ws, finished)


def wait_ready(base, report_id):
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        entry = next((r for r in http(base, "/api/reports") if r["id"] == report_id), None)
        if entry:
            require(entry.get("status") != "failed", f"Report processing failed: {entry.get('error')}")
            if entry.get("status", "ready") == "ready":
                return entry
        time.sleep(0.25)
    raise RuntimeError(f"Timed out waiting for report {report_id}")


def sample(clock, gold):
    value = packet(clock=clock)
    value["hero"]["name"] = "npc_dota_hero_sniper"
    value["hero"]["alive"] = True
    value["player"]["gold"] = gold
    value["player"]["team_slot"] = 0
    if clock == CLOCK + 13:
        value["events"] = [{"event_type": "generic_event", "data": {
            "type": "CHAT_MESSAGE_HERO_KILL", "time": CLOCK + 3.25,
            "playerid1": 5, "playerid2": 0}}]
    return value


def exercise(args, root, collector, model):
    client_root = root / "sender"
    client_root.mkdir()
    agent = Agent(args.agent.resolve(), client_root)
    try:
        server_id = collector.start()
        agent.start()
        match = agent.ingest(sample(-59, 100))["match_id"]
        agent.ingest(sample(CLOCK, 835))
        question = "Was my purchase reasonable at this point?"
        with closing(WebSocket(agent.port)) as ws:
            ws.send("party", {"action":"set_nickname", "value":"Smoke Reviewer"})
            wait_ws(ws, lambda m: True if (m.get("party") or {}).get("nickname") == "Smoke Reviewer" else None)
            ws.send("set_dev_mode", True)
            wait_ws(ws, lambda m: True if m.get("dev_mode") else None)
            ws.send("set_report_endpoint", server_id)
            wait_ws(ws, lambda m: True if m.get("report_endpoint") == server_id else None)
            ws.send("seek_match", {"match_id": match, "clock_seconds": CLOCK})
            selected = wait_ws(ws, lambda m: m.get("selected") if (m.get("selected") or {}).get("requested_clock") == CLOCK else None)
            anchor = {"packet_id": selected["packet_id"], "requested_clock": CLOCK}
            # Seed a plan as stored by the original live agent for a reproducible review.
            plan = {"hero":"sniper","combo":[],"purchases":[{"item":"blink","cost":2250,"reason":"Reposition"}],
                    "selected_intent":"mobility","generating":False,"error":None}
            with closing(sqlite3.connect(agent.db_path)) as db:
                with db:
                    db.execute("""INSERT INTO recorded_overlay_plans(match_id,packet_id,game_clock,applied_ms,plan)
                        VALUES(?,?,?,?,?)""", (match,anchor["packet_id"],CLOCK,int(time.time()*1000),json.dumps(plan)))
            # A different snapshot arrived during the same clock tick while the form was open.
            agent.ingest(sample(CLOCK, 49))
            agent.ingest(sample(CLOCK + 13, 146))
            ws.send("save_ai", {"enabled": True, "base_url": model.base_url, "model":"smoke", "api_key":""})
            wait_ws(ws, lambda m: True if m.get("ai_settings_saved") else None)
            job_id = str(uuid.uuid4())
            ws.send("ask_ai", {"match_id":match, "question":question, "request_id":job_id, "cursor":anchor})

            def answer(message):
                for job in message.get("ai_requests", []):
                    if job["id"] == job_id:
                        require(job["status"] not in ("failed","cancelled","interrupted"), repr(job.get("error")))
                        if job["status"] == "completed":
                            return job["answer"]
                return None

            original_reply = wait_ws(ws, answer)
            draft = {"report_id":str(uuid.uuid4()), "match_id":match, "cursor":anchor,
                     "comment":"Why was Blink recommended on this frame?", "include_chat":True}
            submit(ws, draft)
            wait_ready(collector.base, draft["report_id"])
            full_path = "/api/reports/" + draft["report_id"]
            manifest = http(collector.base, full_path)
            require(manifest.get("game_id") == "dota2", "Game plugin identity is missing")
            require(any(g["id"] == "dota2" for g in http(collector.base, "/api/games")), "Dota plugin missing from registry")
            index = http(collector.base, full_path + "/review")
            require(index["version"] >= 1 and index["graphs"], "Server did not produce the shared review index")
            require(any(e["clock"] == CLOCK + 3.25 and e["kind"] == "kill" and e["other_slot"] == 5
                        for e in manifest["timeline"]["events"]), "Missing timeline kill marker")
            require(manifest["nickname"] == "Smoke Reviewer", "Reporter nickname was not exported")
            require(next(r for r in http(collector.base, "/api/reports") if r["id"] == draft["report_id"])["nickname"] == "Smoke Reviewer", "Listing lost the reporter nickname")
            require(manifest["cursor"] == anchor and manifest["comment"] == draft["comment"], "Report anchor or comment changed")
            require(any(t["question"] == question and t["answer"] == original_reply for t in manifest["chat"]),
                    "The included player conversation is missing")
            http(collector.base, full_path + "/chat", {**anchor, "question": ANALYST_QUESTION, "language":"en",
                "ai":{"provider":"openai", "model":"reviewer-selected-model"}})
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                turns = http(collector.base, full_path + "/chat")
                if turns:
                    turn, = turns
                    require(turn["question"] == ANALYST_QUESTION and turn["packet_id"] == anchor["packet_id"],
                            "Analyst chat lost its cursor or mixed with player chat")
                    require(turn["status"] != "failed", repr(turn["error"]))
                    if turn["status"] == "completed" and turn["answer"]:
                        break
                time.sleep(.1)
            else:
                raise RuntimeError("Analyst AI did not finish")
            messages = next(r["body"]["messages"] for r in model.requests if
                            r["body"]["messages"][-1].get("content") == ANALYST_QUESTION)
            require(any(r["body"].get("model") == "reviewer-selected-model" for r in model.requests),
                    "Reviewer provider settings did not reach the model")
            evidence = next(m["content"] for m in messages if m["content"].startswith("Report evidence (JSON): "))
            selected = json.loads(evidence.split(": ",1)[1])["selected"]
            require(selected["packet_id"] == anchor["packet_id"] and selected["state"]["player"]["gold"] == 835,
                    "The report AI analyzed the wrong snapshot")
            require(selected["recorded_plan"]["purchases"][0]["item"] == "blink" and
                    selected["recorded_plan"]["selected_intent"] == "mobility", "Lost original purchase recommendation")
            later = next(m["content"] for r in model.requests for m in r["body"]["messages"]
                         if m.get("tool_call_id") == "compare-snapshot" and m["role"] == "tool")
            require(json.loads(later)["state"]["player"]["gold"] == 146, "Analyst tool lost the later snapshot")
            duplicated = [p["id"] for p in manifest["packets"] if p["clock"] == CLOCK]
            require(len(duplicated) == 2 and duplicated[0] == anchor["packet_id"], "Duplicate-clock fixture is ambiguous")
            for pid, gold in zip(duplicated, (835,49)):
                point = http(collector.base, full_path + f"/packets/{pid}?clock={CLOCK}")
                require(point["id"] == pid and point["raw"]["player"]["gold"] == gold, "Wrong duplicate-clock frame")
                require("auth" not in point["raw"] and "auth" not in point["raw"].get("previously", {}),
                        "GSI authentication data was exported")

            spool_file = agent.data / "report-outbox.sqlite3"
            # Save the exact staged bytes to reproduce a receiver commit followed by a lost ACK.
            with closing(sqlite3.connect(spool_file)) as spool:
                spool.executescript("""CREATE TABLE smoke_wire(id TEXT PRIMARY KEY, payload BLOB);
                    CREATE TRIGGER smoke_capture AFTER UPDATE OF payload ON outgoing WHEN NEW.payload IS NOT NULL
                    BEGIN INSERT OR REPLACE INTO smoke_wire VALUES (NEW.id,NEW.payload); END;""")
            private = {**draft, "report_id":str(uuid.uuid4()), "include_chat":False}
            submit(ws, private)
            wait_ready(collector.base, private["report_id"])
            require(http(collector.base, "/api/reports/"+private["report_id"])["chat"] is None,
                    "Opted-out conversation reached the report")

        collector.stop()
        agent.stop()
        with closing(sqlite3.connect(spool_file)) as spool:
            with spool:
                updated = spool.execute("""UPDATE outgoing SET sent=0,payload=
                    (SELECT payload FROM smoke_wire WHERE id=?1) WHERE id=?1""",(private["report_id"],))
                require(updated.rowcount == 1, "Missing test outbox record")
        require(server_id == collector.start(), "Receiver identity changed after restart")
        agent.start()
        with closing(WebSocket(agent.port)) as ws:
            submit(ws,private)
            wait_ready(collector.base, private["report_id"])
        receiver_log = (collector.directory / "smoke.log").read_text(encoding="utf-8", errors="replace")
        require("Report committed receipt recovered" in receiver_log, "Lost receipt was not recovered")
        require(sum("Report archive accepted" in line and private["report_id"] in line for line in receiver_log.splitlines()) == 1,
                "Retry resent an already accepted archive")
        require(sum("Report database packets copied" in line and private["report_id"] in line for line in receiver_log.splitlines()) == 1,
                "Retry imported the same archive again")
        listing = http(collector.base, "/api/reports")
        for report_id in (draft["report_id"], private["report_id"]):
            require(sum(row["id"] == report_id for row in listing) == 1, "Missing or duplicated report")
        require(http(collector.base, full_path)["cursor"] == anchor, "Stored cursor changed after restart")
        require(http(collector.base, full_path + "/chat")[0]["status"] == "completed",
                "Analyst chat did not survive PostgreSQL reload")
        if args.browser:
            screenshots = []
            if args.screenshots:
                args.screenshots.mkdir(parents=True, exist_ok=True)
                screenshots = ["--screenshots", str(args.screenshots.resolve())]
            subprocess.run(["node", str(ROOT / "rust/reports-web/browser_smoke.mjs"),
                            "--url", collector.base + "/#" + draft["report_id"], "--packet-id", str(anchor["packet_id"]),
                            "--hero", "sniper", "--clock", str(CLOCK), *screenshots], check=True, timeout=120)
        defaults = http(collector.base, "/api/ai/defaults")
        require(defaults["provider"] == "openai" and not defaults.get("api_key"), "Provider defaults leaked a key or lost provider")
        reference = manifest.get("reference")
        expected = {key: reference[key] for key in ("items", "abilities", "heroes")} if reference else {}
        require(http(collector.base, "/api/reference?report=" + draft["report_id"]) == expected,
                "Browser reference data differs from the archived match")
        ids = [draft["report_id"], private["report_id"]]
        require(http(collector.base, "/api/reports/delete", {"ids":ids})["deleted"] == 2, "Bulk delete lost reports")
        require(http(collector.base, "/api/reports") == [], "Deleted reports remain in listing")
        require(http(collector.base, full_path + "/chat") == [], "Deleted report conversation survived")
        require(http(collector.base, "/api/reports/delete", {"ids":ids})["deleted"] == 0, "Repeated delete is not idempotent")
        print("PASS: iroh upload, exact snapshot on a repeated game-clock second, optional chat, "
              "nickname, reviewer model selection, reference data, bulk deletion, "
              "durable PostgreSQL reports and idempotent retry after receiver restart.", flush=True)
    finally:
        agent.stop(hard=True)
        collector.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, required=True)
    parser.add_argument("--server", type=Path, required=True)
    parser.add_argument("--web-dir", type=Path, default=ROOT/"target/reports-web")
    parser.add_argument("--pg-bin", default=os.environ.get("PG_BIN"))
    parser.add_argument("--database-url", help="An isolated, disposable test database (default: temporary local PostgreSQL)")
    parser.add_argument("--browser", action="store_true", help="Also open the exact report in headless Chromium")
    parser.add_argument("--screenshots", type=Path, help="Save browser QA images at wide and narrow sizes")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="dk2b-reports-") as tmp, closing(MockAi(fixture_reply)) as model:
        model.release.set()
        root = Path(tmp)
        with postgres(root, args.database_url, args.pg_bin) as database:
            exercise(args, root, Collector(args, root, database, model), model)


if __name__ == "__main__":
    main()

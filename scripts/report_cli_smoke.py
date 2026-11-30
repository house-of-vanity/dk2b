"""Send a report to an isolated receiver and exercise Claude/Codex via native JSONL fixtures."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import tempfile
import time
from types import SimpleNamespace
import uuid

from cli_fixture import build_cli_fixture
from report_smoke import Collector, http, postgres, sample, submit, wait_ws
from smoke import Agent, WebSocket, require


def ask(receiver, path, cursor, question, expect_partial=False):
    job = http(receiver.base, path, {**cursor, "question": question, "language": "ru"})
    deadline = time.monotonic() + 25
    partial = False
    while time.monotonic() < deadline:
        row = next(row for row in http(receiver.base, path) if row["seq"] == job["id"])
        if row["status"] == "running":
            partial |= row["answer"] == "CLI partial"
        else:
            require(partial or not expect_partial, "CLI partial was not published during generation")
            return row
        time.sleep(.08)
    raise RuntimeError("Report analyst did not finish")


def exercise(args, root, url):
    capture = root / "prompts"
    capture.mkdir()
    executable = build_cli_fixture(root / "fixture")
    receiver = Collector(args, root, url, SimpleNamespace(base_url="http://127.0.0.1:1"))
    receiver.env.update(DK2B_AI_CLI=str(executable), DK2B_CLI_FIXTURE_DIR=str(capture))
    sender_folder = root / "player"
    sender_folder.mkdir()
    agent = Agent(args.agent.resolve(), sender_folder)
    try:
        agent.start()
        report = str(uuid.uuid4())
        path = f"/api/reports/{report}/chat"
        cursor = None
        for provider in ("claude", "codex"):
            receiver.env["DK2B_AI_PROVIDER"] = provider
            endpoint = receiver.start()
            if cursor is None:
                match = agent.ingest(sample(90, 714))["match_id"]
                with closing(WebSocket(agent.port)) as ws:
                    ws.send("set_dev_mode", True)
                    wait_ws(ws, lambda m: True if m.get("dev_mode") else None)
                    ws.send("set_report_endpoint", endpoint)
                    wait_ws(ws, lambda m: True if m.get("report_endpoint") == endpoint else None)
                    ws.send("seek_match", {"match_id": match, "clock_seconds": 90.0})
                    selected = wait_ws(ws, lambda m: m.get("selected") if (m.get("selected") or {}).get("requested_clock") == 90 else None)
                    cursor = {"packet_id": selected["packet_id"], "requested_clock": 90.0}
                    agent.ingest(sample(90, 51))
                    submit(ws, {"report_id": report, "match_id": match, "cursor": cursor,
                                "comment": "CLI fixture", "include_chat": False})
            answer = ask(receiver, path, cursor, f"fixture_stream {provider}", expect_partial=True)
            require(answer["status"] == "completed" and answer["answer"] == "CLI ответ готов", str(answer))
            calls = []
            for file in capture.glob(provider + "-*.txt"):
                prompt = file.read_text(encoding="utf-8").split("Conversation:\n", 1)[1]
                messages = json.loads(prompt)
                evidence = next(m for m in messages if m["content"].startswith("Report evidence (JSON):"))
                facts = json.loads(evidence["content"].split(": ", 1)[1])["selected"]
                require(facts["packet_id"] == cursor["packet_id"] and facts["state"]["player"]["gold"] == 714,
                        "CLI did not receive the original report packet")
                for result in messages:
                    if result["role"] == "tool":
                        calls.append(json.loads(result["content"]))
            require(any(v["state"]["player"]["gold"] == 714 for v in calls), "Missing report-scoped tool turn")
            failure = ask(receiver, path, cursor, f"fixture_fail {provider}")
            require(failure["status"] == "failed" and "fixture authentication failed" in failure["error"],
                    "CLI diagnostic was not persisted")
            receiver.stop()
    finally:
        receiver.stop()
        agent.stop(hard=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", required=True, type=Path)
    parser.add_argument("--server", required=True, type=Path)
    parser.add_argument("--web-dir", required=True, type=Path)
    parser.add_argument("--pg-bin", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="dk2b-report-cli-") as temp:
        with postgres(Path(temp), None, args.pg_bin) as url:
            exercise(args, Path(temp), url)
    print("PASS: Claude/Codex JSONL, exact snapshot and tool calls, streaming partials, stored errors and answers")

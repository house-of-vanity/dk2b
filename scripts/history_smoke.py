"""Exercise the saved-match cursor, provider prompt and history tools with an isolated agent."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
import threading
import uuid

from ai_smoke import Watch, wait_until, chat_contract, write_knowledge
from smoke import Agent, packet, require


class ReviewModel(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        messages = body["messages"]
        instruction, selected = chat_contract(messages, mode="MATCH REVIEW")
        language = "ru" if "Respond in Russian" in instruction else "en" if "Respond in English" in instruction else None
        require(language and "canonical English" in instruction, "Missing chat language or entity name policy")
        self.server.languages.append(language)
        self.server.prompts.append(selected)
        results = [json.loads(m["content"]) for m in messages if m["role"] == "tool"]
        self.server.results.extend(results)
        if body.get("tools") and not results:
            message = {"role": "assistant", "tool_calls": [{
                "id": "later_state", "type": "function",
                "function": {"name": "state_at", "arguments": json.dumps({"clock_seconds": 999})},
            }]}
            reason = "tool_calls"
        else:
            seconds, kills = selected['clock_seconds'], selected['state']['player']['kills']
            answer = f"На {seconds:g} с убийств: {kills}." if language == "ru" else f"Selected {seconds:g}s: {kills} kills."
            if results:
                latest = results[0]
                seconds, kills = latest['clock_seconds'], latest['state']['player']['kills']
                answer += f" На {seconds:g} с убийств: {kills}." if language == "ru" else f" Later {seconds:g}s: {kills} kills."
            message = {"role": "assistant", "content": answer}
            reason = "stop"
        data = json.dumps({"choices": [{"message": message, "finish_reason": reason}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-review-") as temporary:
        agent = Agent(binary, Path(temporary))
        model = ThreadingHTTPServer(("127.0.0.1", 0), ReviewModel)
        model.prompts = []
        model.results = []
        model.languages = []
        server_thread = threading.Thread(target=model.serve_forever, daemon=True)
        server_thread.start()
        ws = None
        try:
            write_knowledge(agent.data/"knowledge")
            agent.start()
            for clock, kills in [(-5, 0), (45, 2), (180, 7)]:
                state = packet(clock=clock)
                state["player"]["kills"] = kills
                if clock >= 45:
                    item = "item_mithril_hammer" if clock == 45 else "item_desolator"
                    state["items"] = {"slot0":{"name":item}, "quickbuy":[{"name":"item_desolator"}]}
                match_id = agent.ingest(state)["match_id"]
            menu = packet()
            menu["player"]["activity"] = "menu"
            agent.ingest(menu, saved=False)
            ws = Watch(agent.port)

            def language_is(expected):
                ws.send("refresh")
                return wait_until(lambda: ws.receive().get("language") == expected, "UI language " + expected)

            ws.send("set_language", "ru")
            language_is("ru")

            def seek(clock):
                ws.send("seek_match", {"match_id": match_id, "clock_seconds": clock})
                def picked():
                    selected = ws.receive().get("selected")
                    if selected and selected["requested_clock"] == clock:
                        return selected
                return wait_until(picked, "seek acknowledgement")

            first = seek(-5)
            require(first["clock_bounds"] == [-5, 180] and first["clock"] == -5, "Missing pregame selection")
            gap = seek(120)
            require(gap["clock"] == 45 and gap["latest"]["player"]["kills"] == 2, "Wrong state during capture gap")
            cursor = {"packet_id": gap["packet_id"], "requested_clock": gap["requested_clock"]}
            config = {"enabled": True, "base_url": f"http://127.0.0.1:{model.server_port}/v1", "model": "mock", "tools_enabled": True}
            ws.send("save_ai", config)

            def terminal(predicate):
                def finished():
                    snapshot = ws.receive()
                    require(not snapshot.get("error"), str(snapshot.get("error")))
                    return next((job for job in snapshot["ai_requests"] if predicate(job)
                                 and job["status"] in ("completed", "failed")), None)
                result = wait_until(finished, "review response")
                require(result["status"] == "completed", str(result["error"]))
                return result

            question = str(uuid.uuid4())
            ws.send("ask_ai", {"question": "Compare this snapshot with the latest recorded kills.",
                               "match_id": match_id, "cursor": cursor, "request_id": question})
            original = terminal(lambda job: job["id"] == question)
            require(original["answer"] == "На 45 с убийств: 2. На 180 с убийств: 7.", original["answer"])
            require(original["requested_clock"] == 120 and original["anchor_clock"] == 45, "Job lost cursor")
            # A later arrival plus a reopened connection must not change the evidence for a retry.
            ws.close()
            ws = None
            agent.stop()
            agent.start()
            state = packet(clock=240)
            state["player"]["kills"] = 11
            agent.ingest(state)
            agent.ingest(menu, saved=False)
            ws = Watch(agent.port)
            language_is("ru")
            require(seek(240)["latest"]["player"]["kills"] == 11, "Later arrival missing")
            ws.send("retry_ai", {"request_id": question})
            retry = terminal(lambda job: job["retry_of"] == question)
            require(retry["answer"] == original["answer"], "Retry lost the original review window")
            for key in ["anchor_packet_id", "requested_clock", "anchor_clock", "history_end_packet_id"]:
                require(retry[key] == original[key], f"Retry changed {key}")
            config["tools_enabled"] = False
            ws.send("set_language", "en")
            language_is("en")
            ws.send("save_ai", config)
            ws.send("ask_ai", {"question": "Describe the selected moment.", "match_id": match_id,
                               "cursor": cursor, "request_id": (no_tools := str(uuid.uuid4()))})
            require(terminal(lambda job: job["id"] == no_tools)["answer"] == "Selected 45s: 2 kills.",
                    "Review snapshot missing with tools disabled")
            require(len(model.prompts) == 5, "Unexpected provider turn count")
            require(model.languages == ["ru", "ru", "ru", "ru", "en"], "Wrong language for the review or retry")
            for snap in model.prompts:
                require(snap["requested_clock_seconds"] == 120
                        and snap["clock_seconds"] == 45, "Wrong selected clock in provider input")
                require(snap["state"]["owned_shop_items"] == ["mithril_hammer"],
                        "Historical selection inherited a completed item from the queue or a later snapshot")
            require(len(model.results) == 2 and all(r["clock_seconds"] == 180 and
                    r["state"]["owned_shop_items"] == ["desolator"] for r in model.results),
                    "Historical tool result or its retry lost the item owned at that clock")
            print("PASS: scripted archive turns preserve the expert policy, language, selected inventory and later tool evidence across restart/retry")
        finally:
            if ws:
                ws.close()
            agent.stop(hard=True)
            model.shutdown()
            model.server_close()
            server_thread.join(5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=Path("target/release/dk2b.exe"))
    run(parser.parse_args().binary.resolve())

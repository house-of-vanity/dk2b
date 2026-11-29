"""Local fixtures for preview.py --showcase. Replies and purchases are illustrative."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import subprocess
from threading import Thread
import time
import urllib.request

from smoke import WebSocket


ANSWER = ("В этом примере у Crystal Maiden есть Blink Dagger и Tranquil Boots. "
          "Останься за союзником до начала драки. Используй Frostbite после его выхода на цель, "
          "а Blink Dagger сохрани для смены позиции.")


def example_reply(messages):
    if "dk2b_overlay_plan" not in messages[0]["content"]:
        return ANSWER
    context = json.loads(messages[-1]["content"])
    shop = list(context["eligible_purchases"])
    options = []
    for item, reason in [("glimmer_cape", "Прикрыть союзника во время отхода."),
                         ("force_staff", "Сменить позицию после инициации."),
                         ("black_king_bar", "Защитить канал ультимейта."),
                         ("aether_lens", "Держать дистанцию при использовании Frostbite.")]:
        if item in shop:
            options.append({"item": item, "reason_ru": reason, "reason": "Sample support purchase."})
    for item in shop:
        if len(options) >= 4:
            break
        if all(p["item"] != item for p in options):
            options.append({"item": item, "reason_ru": "Пример альтернативы для этого закупа.",
                            "reason": "Example alternative for this build."})
    return json.dumps({"combo": context["abilities"][:2], "purchases": options,
                       "intents": [{"purpose": p, "purchases": options} for p in context["allowed_purposes"][:3]]})


class DemoProvider:
    def __init__(self):
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def reply(self, value):
                body = json.dumps(value).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                self.reply({"data": [{"id": "dk2b-demo"}]})

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                self.reply({"choices": [{"finish_reason": "stop", "message": {
                    "role": "assistant", "content": example_reply(body["messages"])}}]})

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/v1"


def keep_playing(process, port, token, packet, provider):
    try:
        ws = WebSocket(port, token)
        try:
            ws.command("ask_ai", {"question": "Как занять позицию в следующей драке?"})
        finally:
            ws.close()
        while process.poll() is None:
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                packet["provider"]["timestamp"] = int(time.time())
                packet["map"]["clock_time"] += 5
                request = urllib.request.Request(f"http://127.0.0.1:{port}/gsi", json.dumps(packet).encode(),
                                                 {"Content-Type": "application/json"})
                try:
                    urllib.request.urlopen(request, timeout=2).close()
                except OSError:
                    break
    finally:
        provider.server.shutdown()
        provider.server.server_close()

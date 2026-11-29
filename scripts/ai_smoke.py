"""Durable AI/SSE/tool/reconnect proof. Only isolated data and a loopback mock model."""
import argparse
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import queue
import socket
from pathlib import Path
import sqlite3
import tempfile
import threading
import time
import uuid
from smoke import Agent, WebSocket, packet, require


MATCHUP_QUESTION = "Против скелета что делать: пушить или искать драку?"
MATCHUP_CLARIFICATION = "рэйз кинг"
MOCK_CLARIFICATION = "Кого ты называешь скелетом?"


def chat_contract(messages, language=None, mode=None):
    """Inspect what the provider actually received, including tool continuations."""
    roles = [m["role"] for m in messages]
    require(roles and roles[0] == "system" and roles.count("system") == 1,
            f"Expected one initial system message; got roles {roles}")
    policy = messages[0]["content"]
    require("expert teammate" in policy and "canonical English" in policy, "Missing common coaching policy")
    normalized = policy.replace("–", "-")
    require("1-2" in normalized and "12-25" in normalized, "Default concise answer policy missing")
    require("alternative" in policy and "specific threat or outcome" in policy,
            "Missing guidance to connect choices to concrete reasons")
    require("recipe" in policy and "component lists" in policy and "unless asked" in policy,
            "Missing distinction between a short decision and requested shopping details")
    if language:
        require("Respond in " + language in policy, "Wrong reply language")
    if mode:
        require(mode in policy, "Wrong match mode")
    marker = " Snapshot: "
    require(marker in policy, "No pinned snapshot in the provider system message")
    snapshot, _ = json.JSONDecoder().raw_decode(policy.split(marker, 1)[1])
    return policy, snapshot


def verify_clarification(messages, prior_answer):
    dialogue = [(m["role"], m.get("content", "")) for m in messages if m["role"] in ("user", "assistant")]
    index = next((i for i, (role, text) in enumerate(dialogue)
                  if role == "user" and text.endswith(MATCHUP_QUESTION)), None)
    require(index is not None and dialogue[index+1:index+3] == [
        ("assistant", prior_answer), ("user", MATCHUP_CLARIFICATION)
    ], "Previous question, answer and follow-up were lost or reordered")
    require("Wraith King" in messages[0]["content"], "Clarified hero missing from provider grounding")


def write_knowledge(directory):
    directory.mkdir(exist_ok=True)
    fixtures = {
        "heroes": {
            "1": {"name":"npc_dota_hero_sniper", "localized_name":"Sniper"},
            "42": {"name":"npc_dota_hero_skeleton_king", "localized_name":"Wraith King"},
            "2": {"name":"npc_dota_hero_axe", "localized_name":"Axe"},
        },
        "items": {
            "blink": {"dname":"Blink Dagger", "cost":2250},
            "mithril_hammer": {"dname":"Mithril Hammer", "cost":1600},
            "desolator": {"dname":"Desolator", "cost":3500, "abilities":[
                {"type":"passive", "title":"Corruption", "description":"Fixture armor reduction"}]},
        },
        "abilities": {"sniper_headshot":{"dname":"Headshot", "desc":"Fixture description"}},
        "hero_abilities": {"npc_dota_hero_sniper":{"abilities":["sniper_headshot"]}},
        "patch": [{"name":"fixture-patch"}],
    }
    for name, data in fixtures.items():
        (directory / (name + ".json")).write_text(json.dumps(data), encoding="utf-8")


class Watch:
    """Like the real GUI worker, always drain unsolicited streaming snapshots."""
    def __init__(self,port,token=None):
        self.ws=WebSocket(port) if token is None else WebSocket(port,token)
        self.queue=queue.Queue(maxsize=256)
        self.closed=threading.Event()
        def read():
            while not self.closed.is_set():
                try: value=self.ws.receive()
                except (OSError,AssertionError): return
                if self.queue.full(): self.queue.get_nowait()
                self.queue.put_nowait(value)
        self.thread=threading.Thread(target=read,daemon=True)
        self.thread.start()
    def send(self,*args): self.ws.send(*args)
    def receive(self): return self.queue.get(timeout=5)
    def close(self):
        self.closed.set()
        try:self.ws.sock.shutdown(socket.SHUT_RDWR)
        except OSError:pass
        self.ws.close()
        self.thread.join(2)


def wait_until(probe, label, timeout=15):
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        value=probe()
        if value:
            return value
        time.sleep(0.04)
    raise AssertionError("Timed out: "+label)


class Model:
    def __init__(self):
        self.calls=[]
        self.gates={key:threading.Event() for key in ("stream", "cancel", "restart")}
        owner=self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self,*_): pass

            def do_POST(self):
                body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                question=next(m["content"] for m in reversed(body["messages"]) if m["role"]=="user")
                owner.calls.append((question,body))
                occurrence=sum(q==question for q,_ in owner.calls)
                try:
                    if question=="transport_retry" and occurrence==1:
                        self.connection.shutdown(socket.SHUT_RDWR)
                        self.connection.close()
                        return
                    if question=="retry" and occurrence==1:
                        self.reply({"error":{"message":"intentional mock overload"}},503)
                        return
                    if question=="empty":
                        self.reply({"choices":[{"message":{"content":""},"finish_reason":"stop"}]})
                        return
                    self.send_response(200)
                    self.send_header("Content-Type","text/event-stream")
                    self.end_headers()
                    if question in owner.gates:
                        self.event({"choices":[{"delta":{"content":"Часть "},"finish_reason":None}]},split=True)
                        owner.gates[question].wait(timeout=15)
                        self.event({"choices":[{"delta":{"content":"завершена"},"finish_reason":"stop"}]})
                    elif question==MATCHUP_QUESTION:
                        self.event({"choices":[{"delta":{"content":MOCK_CLARIFICATION},"finish_reason":"stop"}]})
                    elif question=="drop":
                        self.event({"choices":[{"delta":{"content":"partial before disconnect"},"finish_reason":None}]})
                        return
                    elif question=="length":
                        self.event({"choices":[{"delta":{"reasoning_content":"not final content"},"finish_reason":"length"}]})
                    elif question=="tools":
                        tools=[m for m in body["messages"] if m["role"]=="tool"]
                        if len(tools)<4:
                            calls=[("current_state",{}),("state_at",{"clock_seconds":60}),("match_timeline",{"from_seconds":0,"to_seconds":120}),("lookup_entities",{"names":["sniper","blink"]})]
                            self.tool_calls(calls,0)
                        elif len(tools)==4:
                            self.tool_calls([("match_summary",{}),("find_matches",{"hero":"axe"})],4)
                        else:
                            self.event({"choices":[{"delta":{"content":"Данные прочитаны"},"finish_reason":"stop"}]})
                    else:
                        self.event({"choices":[{"delta":{"content":"Готово: "+question},"finish_reason":"stop"}]})
                    self.wfile.write(b"data: [DONE]\n\n")
                    self.wfile.flush()
                except (BrokenPipeError,ConnectionResetError,ConnectionAbortedError):
                    pass

            def reply(self,body,status=200):
                data=json.dumps(body).encode()
                self.send_response(status)
                self.send_header("Content-Type","application/json")
                self.send_header("Content-Length",str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def event(self,value,split=False):
                data=("data: "+json.dumps(value,ensure_ascii=False)+"\n\n").encode()
                if split:
                    # Split in the middle of a multibyte Cyrillic character.
                    at=data.index("Ч".encode())+1
                    self.wfile.write(data[:at]);self.wfile.flush();time.sleep(0.08)
                    data=data[at:]
                self.wfile.write(data);self.wfile.flush()

            def tool_calls(self,calls,offset):
                for index,(name,args) in enumerate(calls):
                    arguments=json.dumps(args)
                    middle=len(arguments)//2
                    self.event({"choices":[{"delta":{"tool_calls":[{"index":index,"id":f"call_{offset+index}","type":"function","function":{"name":name,"arguments":arguments[:middle]}}]},"finish_reason":None}]})
                    self.event({"choices":[{"delta":{"tool_calls":[{"index":index,"function":{"arguments":arguments[middle:]}}]},"finish_reason":None}]})
                self.event({"choices":[{"delta":{},"finish_reason":"tool_calls"}]})

        self.server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
        self.server.daemon_threads=True
        self.thread=threading.Thread(target=self.server.serve_forever,daemon=True)
        self.thread.start()
        self.url=f"http://127.0.0.1:{self.server.server_port}/v1"

    def close(self):
        for gate in self.gates.values(): gate.set()
        self.server.shutdown();self.server.server_close();self.thread.join(5)


def run(binary):
    checks=[]
    with tempfile.TemporaryDirectory(prefix="doka-ai-proof-") as temporary:
        agent=Agent(binary,Path(temporary))
        model=Model();ws=None
        def jobs():
            with closing(sqlite3.connect(agent.db_path)) as db:
                db.row_factory=sqlite3.Row
                return [dict(row) for row in db.execute("SELECT * FROM ai_requests ORDER BY rowid")]
        def job(key):
            return next((r for r in jobs() if r["id"]==key),None)
        def status(key,expected):
            return wait_until(lambda:(r if (r:=job(key)) and r["status"] in expected else None),"request "+key)
        def partial(key):
            row=job(key)
            if row and row["status"] in ("failed","cancelled","completed"):
                raise AssertionError("No pending partial: "+str(row))
            return row if row and row["answer"]=="Часть " else None
        def ask(question,match_id):
            key=str(uuid.uuid4())
            ws.send("ask_ai",{"question":question,"match_id":match_id,"request_id":key})
            wait_until(lambda:job(key),"persisted request")
            return key
        try:
            agent.start()
            first=agent.ingest(packet(clock=60))["match_id"]
            second=agent.ingest(packet("9876543211",clock=70))["match_id"]
            ws=Watch(agent.port)
            ws.send("save_ai",{"enabled":True,"base_url":model.url,"model":"mock","api_key":"","max_tokens":4096,"tools_enabled":True})
            wait_until(lambda:json.loads((agent.data/"config.json").read_text())["ai"]["enabled"],"configuration")

            # Keep lookup deterministic/offline while testing the actual tool round-trip.
            write_knowledge(agent.data/"knowledge")

            stream=ask("stream",first)
            initial_partial=wait_until(lambda:partial(stream),"committed partial stream")
            require(initial_partial["status"]=="streaming","Partial was not streamed")
            anchor=initial_partial["anchor_packet_id"]
            changed=packet(clock=90);changed["player"]["kills"]=99
            agent.ingest(changed)
            ws.close();ws=None
            model.gates["stream"].set()
            result=status(stream,{"completed","failed"})
            require(result["status"]=="completed" and result["answer"]=="Часть завершена","Window disconnect cancelled generation")
            require(result["anchor_packet_id"]==anchor,"Anchor moved during generation")
            checks.append("UTF-8 SSE partial text committed; socket disconnect does not cancel; GSI saves concurrently")

            ws=Watch(agent.port)
            ws.send("select_match",first)
            snapshot=wait_until(lambda:(s if (s:=ws.receive()).get("selected",{} ) and s["selected"]["summary"]["id"]==first and any(r["id"]==stream for r in s["ai_requests"]) else None),"historical conversation reattached")
            require(any(r["answer"]=="Часть завершена" for r in snapshot["ai_requests"]),"Historical answer not restored")
            checks.append("Historical match chat restored after reconnect")

            tool_job=ask("tools",first)
            result=status(tool_job,{"completed","failed"})
            require(result["status"]=="completed",str(result["error"]))
            trace=json.loads(result["tool_trace"])
            require({t["name"] for t in trace}=={"automatic_context","current_state","state_at","match_timeline","lookup_entities","match_summary","find_matches"},"Missing tools")
            require(next(t for t in trace if t["name"]=="current_state")["result"]["match_id"]==first,"Wrong match context")
            state_at=next(t for t in trace if t["name"]=="state_at")["result"]
            require(state_at["state"]["player"]["kills"]==4,"Historical time lookup wrong")
            require(state_at["state"]["owned_shop_items"] is None,"Missing inventory was interpreted as observed empty slots")
            require(next(t for t in trace if t["name"]=="lookup_entities")["result"]["entities"][1]["definition"]["cost"]==2250,"Knowledge lookup failed")
            request_body=next(body for q,body in model.calls if q=="tools")
            require(any(m.get("content")=="Часть завершена" for m in request_body["messages"]),"Persisted conversation omitted")
            checks.append("Six typed tools, fragmented tool calls, pinned history and offline knowledge lookup")

            quality=ask("Купить дагер?",second)
            require(status(quality,{"completed","failed"})["status"]=="completed","Knowledge request failed")
            body=next(body for q,body in model.calls if q=="Купить дагер?")
            prompt,_=chat_contract(body["messages"], "English", "LIVE MODE")
            require("2250" in prompt and "Blink Dagger" in prompt,"Cached item facts not injected before first generation")
            require("LIVE MODE" in prompt and "Выбор предмета" in prompt,"Relevant principles or concise live instructions missing")
            checks.append("Russian alias resolves to cached item facts before generation; relevant principles and concise live prompt included")

            deso=ask("стоит купить дезолятор?",second)
            deso_result=status(deso,{"completed","failed"})
            require(deso_result["status"]=="completed","Desolator request failed")
            trace=json.loads(deso_result["tool_trace"])
            auto=next(t for t in trace if t["name"]=="automatic_context")
            require(auto["knowledge"]["question_entities"]==["desolator"],"Russian target item not resolved")
            require(auto["facts"]["entities"][0]["definition"]["cost"]==3500,"Target item cost missing from persisted facts")
            require(auto["facts"]["entities"][0]["definition"]["abilities"][0]["type"]=="passive","Passive effect omitted from compact grounding")
            checks.append("Desolator regression: question entity takes priority and exact fixture cost is grounded and persisted")

            ws.send("set_language", "ru")
            wait_until(lambda:json.loads((agent.data/"config.json").read_text()).get("language")=="ru", "Russian language saved")
            inventory = packet("9876543211", clock=80)
            inventory["items"] = {"slot0":{"name":"item_mithril_hammer"}, "slot1":{"name":"empty"},
                                  "quickbuy":[{"name":"item_desolator"}]}
            inventory["player"]["quickbuy"] = ["item_desolator"]
            agent.ingest(inventory)
            first_turn = status(ask(MATCHUP_QUESTION, second), {"completed","failed"})
            require(first_turn["answer"] == MOCK_CLARIFICATION, str(first_turn["error"]))
            _, snapshot = chat_contract(next(body for q,body in model.calls if q==MATCHUP_QUESTION)["messages"],
                                        "Russian", "LIVE MODE")
            require(snapshot["state"]["owned_shop_items"] == ["mithril_hammer"],
                    "Quickbuy or components marked Desolator as already owned")
            inventory["map"]["clock_time"] = 100
            inventory["items"] = {"slot0":{"name":"item_desolator"}}
            agent.ingest(inventory)
            follow = status(ask(MATCHUP_CLARIFICATION, second), {"completed","failed"})
            require(follow["status"] == "completed", str(follow["error"]))
            body = next(body for q,body in model.calls if q==MATCHUP_CLARIFICATION)
            _, snapshot = chat_contract(body["messages"], "Russian", "LIVE MODE")
            verify_clarification(body["messages"], MOCK_CLARIFICATION)
            grounding = next(t for t in json.loads(follow["tool_trace"]) if t["name"] == "automatic_context")
            require("skeleton_king" in grounding["knowledge"]["question_entities"], "Clarification lost the named hero")
            require(snapshot["state"]["owned_shop_items"] == ["desolator"], "Completed item missing at new clock")
            checks.append("Russian clarification retains the previous decision and resolves Wraith King; separate snapshots confirm components/queue versus owned Desolator")

            for question,needle in [("empty","empty"),("length","limit"),("drop","completion")]:
                key=ask(question,second)
                result=status(key,{"failed","completed"})
                require(result["status"]=="failed" and needle in (result["error"] or ""),"Silent/incorrect failure: "+question)
                if question=="drop":require(result["answer"]=="partial before disconnect","Dropped partial text lost")
            checks.append("Empty output, token exhaustion and broken stream produce durable explicit errors")

            failed=ask("retry",second)
            require(status(failed,{"failed"})["error"].find("503")>=0,"HTTP status not reported")
            ws.send("retry_ai",{"request_id":failed})
            retry=wait_until(lambda:next((r for r in jobs() if r["retry_of"]==failed),None),"retry row")
            completed=status(retry["id"],{"completed","failed"})
            require(completed["status"]=="completed" and completed["anchor_packet_id"]==job(failed)["anchor_packet_id"],"Retry lost original scope")
            checks.append("HTTP error retained; retry creates new attempt on the same snapshot")

            transport=ask("transport_retry",second)
            require(status(transport,{"completed","failed"})["status"]=="completed","Transient closed connection did not reconnect")
            require(sum(q=="transport_retry" for q,_ in model.calls)==2,"Transport retry did not perform exactly one reconnect")
            checks.append("Connection closed before HTTP headers reconnects automatically")

            key=ask("idempotent",second)
            status(key,{"completed"})
            before=len(model.calls)
            ws.send("ask_ai",{"question":"idempotent","match_id":second,"request_id":key})
            time.sleep(0.2)
            require(len(model.calls)==before and len([r for r in jobs() if r["id"]==key])==1,"Reconnect replay duplicated request")
            checks.append("Client request IDs deduplicate replay")

            cancel=ask("cancel",second)
            wait_until(lambda:job(cancel)["answer"]=="Часть ","partial before cancel")
            ws.send("cancel_ai",{"request_id":cancel})
            require(status(cancel,{"cancelled"})["answer"]=="Часть ","Cancel lost partial")
            model.gates["cancel"].set()
            checks.append("Explicit cancellation preserves partial answer")

            interrupted=ask("restart",first)
            wait_until(lambda:job(interrupted)["answer"]=="Часть ","partial before hard stop")
            ws.close();ws=None
            agent.stop(hard=True)
            model.gates["restart"].set()
            agent.start()
            recovered=job(interrupted)
            require(recovered["status"]=="interrupted" and recovered["answer"]=="Часть " and recovered["error"],"Restart left ghost generation")
            ws=Watch(agent.port)
            after=ask("after restart",first)
            require(status(after,{"completed","failed"})["status"]=="completed","Historical AI after restart failed without live GSI")
            body=next(body for q,body in model.calls if q=="after restart")
            require(any(m.get("content")=="Данные прочитаны" for m in body["messages"]),"History lost across daemon restart")
            checks.append("Crash recovery marks interrupted jobs and preserves history; archived chat works without a live game")
            for _, body in model.calls:
                chat_contract(body["messages"])
            checks.append("One expert teammate policy precedes history on every HTTP turn, including tools")

            ws.close();ws=None
            agent.stop()
            print(json.dumps({"status":"PASS","checks":checks,"timeout_seconds":600,"real_dota_started":False,"external_llm_used":False,
                              "scope":"Provider inputs, transport and persistence. Answers are scripted."},ensure_ascii=False,indent=2))
        finally:
            if ws is not None: ws.close()
            model.close()
            if agent.process is not None and agent.process.poll() is None: agent.stop(hard=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,default=Path(__file__).resolve().parents[1]/"target/release/dk2b.exe")
    run(parser.parse_args().binary.resolve())

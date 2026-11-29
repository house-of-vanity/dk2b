"""Explicit, tiny real-provider diagnostic with synthetic match data only."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile
import time
from smoke import Agent,WebSocket,packet,require
from ai_smoke import Watch

def run(binary,settings,provider):
    configured=json.loads(settings.read_text(encoding="utf-8"))["ai"]
    with tempfile.TemporaryDirectory(prefix="dk2b-real-model-proof-") as temporary:
        agent=Agent(binary,Path(temporary));ws=None
        fixture=json.loads((agent.data/"config.json").read_text())
        fixture["ai"]={**configured,"enabled":True,"max_tokens":1024,"tools_enabled":True,"disable_thinking":True,"provider":provider}
        (agent.data/"config.json").write_text(json.dumps(fixture))
        try:
            agent.start()
            earlier=packet(clock=10);earlier["hero"]["name"]="npc_dota_hero_sniper"
            agent.ingest(earlier)
            target=agent.ingest(packet(clock=60))["match_id"]
            ws=Watch(agent.port)
            ws.send("ask_ai",{"match_id":target,"question":"Назови героя из сохранённой записи этого матча на 0:10. Вызови state_at с clock_seconds=10, текущий герой из снимка не подходит. Ответь только названием героя на 0:10."})
            deadline=time.monotonic()+90
            previous=None
            while time.monotonic()<deadline:
                with closing(sqlite3.connect(agent.db_path)) as db:
                    row=db.execute("SELECT status,answer,error,tool_trace FROM ai_requests ORDER BY rowid DESC LIMIT 1").fetchone()
                if row:
                    if row[0]!=previous:
                        print("status:",row[0],flush=True);previous=row[0]
                    if row[0] in ("completed","failed","cancelled"):
                        trace=json.loads(row[3]);names=[step["name"] for step in trace]
                        print(json.dumps({"status":row[0],"answer":row[1],"error":row[2],"tools":names,"synthetic_match_only":True},ensure_ascii=True,indent=2))
                        require(row[0]=="completed" and row[1].strip() and "state_at" in names and "sniper" in row[1].lower(),"Real model tool round-trip failed")
                        return
                time.sleep(0.1)
            raise AssertionError("Real model diagnostic exceeded 90 seconds")
        finally:
            if ws:ws.close()
            if agent.process is not None and agent.process.poll() is None:agent.stop()

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--settings",type=Path,required=True)
    parser.add_argument("--provider",choices=["openai","claude","codex"],default="openai")
    args=parser.parse_args()
    run(args.binary.resolve(),args.settings,args.provider)

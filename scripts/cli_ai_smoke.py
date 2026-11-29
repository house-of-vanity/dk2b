"""Real daemon + native fake JSONL CLIs: tools, partials, errors and cancellation."""
import argparse,json,tempfile,time,sqlite3
from pathlib import Path
from contextlib import closing
from cli_fixture import build_cli_fixture
from smoke import Agent,packet,require
from ai_smoke import (Watch, wait_until, write_knowledge, chat_contract, verify_clarification,
                      MATCHUP_QUESTION, MATCHUP_CLARIFICATION)


def verify_turns(captures, provider, prior_answer):
    """Check initial and tool-result inputs at the CLI stdin boundary."""
    tools_seen = set()
    expected_items = {MATCHUP_QUESTION: ["mithril_hammer"], MATCHUP_CLARIFICATION: ["desolator"]}
    for capture in captures.glob(provider + "-*.txt"):
        prompt = capture.read_text(encoding="utf-8")
        messages = json.loads(prompt.split("Conversation:\n", 1)[1])
        _, snapshot = chat_contract(messages, "Russian", "LIVE MODE")
        latest = next(m["content"] for m in reversed(messages) if m["role"] == "user")
        if latest not in expected_items:
            continue
        expected = expected_items[latest]
        require(snapshot["state"]["owned_shop_items"] == expected, "Wrong CLI inventory at question")
        for result in (m for m in messages if m["role"] == "tool"):
            require(json.loads(result["content"])["state"]["owned_shop_items"] == expected,
                    "CLI tool inventory differed from initial snapshot")
            tools_seen.add(latest)
        if latest == MATCHUP_CLARIFICATION:
            verify_clarification(messages, prior_answer)
    require(tools_seen == set(expected_items), "Missing CLI follow-up tool result")

p=argparse.ArgumentParser();p.add_argument('--binary',type=Path,required=True);args=p.parse_args()
exe = build_cli_fixture(Path(__file__).resolve().parents[1] / 'target/cli-proof')
with tempfile.TemporaryDirectory(prefix='dk2b-cli-smoke-') as temporary:
 agent=Agent(args.binary.resolve(),Path(temporary));ws=None
 captures=Path(temporary)/'prompts';captures.mkdir()
 agent.env['DK2B_CLI_FIXTURE_DIR']=str(captures)
 write_knowledge(agent.data/'knowledge')
 def rows():
  with closing(sqlite3.connect(agent.db_path)) as db:
   db.row_factory=sqlite3.Row
   return [dict(r) for r in db.execute('select * from ai_requests order by rowid desc')]
 def ask(q,match):
  ws.send('ask_ai',{'question':q,'match_id':match});return wait_until(lambda:next((r for r in rows() if r['question']==q and r['match_id']==match),None),'persisted question')['id']
 def state(id,terminal):return wait_until(lambda:next((r for r in rows() if r['id']==id and r['status'] in terminal),None),'CLI status',25)
 try:
  agent.start();ws=Watch(agent.port)
  ws.send('set_language','ru')
  wait_until(lambda:json.loads((agent.data/'config.json').read_text()).get('language')=='ru','language saved')
  for index,provider in enumerate(['claude','codex']):
   state_packet=packet(str(9876543210+index),clock=60)
   state_packet['items']={'slot0':{'name':'item_mithril_hammer'},'quickbuy':[{'name':'item_desolator'}]}
   state_packet['player']['quickbuy']=['item_desolator']
   target=agent.ingest(state_packet)['match_id']
   cfg={'enabled':True,'provider':provider,'claude_path':str(exe),'codex_path':str(exe),'model':'','tools_enabled':True}
   ws.send('save_ai',cfg)
   wait_until(lambda:json.loads((agent.data/'config.json').read_text())['ai'].get('provider')==provider,'provider saved')
   key=ask(provider+' tools',target);r=state(key,{'completed','failed'})
   require(r['status']=='completed' and r['answer']=='CLI ответ готов',str(r['error']))
   require(any(t['name']=='current_state' for t in json.loads(r['tool_trace'])),'CLI tool bridge absent')
   first=state(ask(MATCHUP_QUESTION,target),{'completed','failed'})
   require(first['status']=='completed', str(first['error']))
   state_packet['map']['clock_time']=90
   state_packet['items']={'slot0':{'name':'item_desolator'}}
   agent.ingest(state_packet)
   follow=state(ask(MATCHUP_CLARIFICATION,target),{'completed','failed'})
   require(follow['status']=='completed',str(follow['error']))
   verify_turns(captures, provider, first['answer'])
   key=ask('fixture_fail '+provider,target);r=state(key,{'failed','completed'})
   require(r['status']=='failed' and 'fixture authentication failed' in r['error'],'CLI stderr failure lost')
   key=ask('fixture_cancel '+provider,target);state(key,{'streaming'})
   ws.send('cancel_ai',{'request_id':key});r=state(key,{'cancelled','failed'})
   require(r['status']=='cancelled' and r['answer']=='CLI partial','CLI partial/cancellation lost')
  print(json.dumps({'status':'PASS','providers':['claude','codex'],'checks':['JSONL protocol','system policy and pinned inventory on initial and tool turns','Wraith King clarification with preserved match conversation','persisted answer','stderr/auth error','partial output and cancellation'],'real_cli_or_dota_started':False,'scope':'Captured inputs to scripted CLI fixtures only.'}))
 finally:
  if ws:ws.close()
  if agent.process is not None and agent.process.poll() is None:agent.stop()

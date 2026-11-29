"""Opt-in real model regression, isolated synthetic Sniper game and local constants only."""
import argparse,json,shutil,sqlite3,tempfile,time
from pathlib import Path
from contextlib import closing
from smoke import Agent,packet,require
from ai_smoke import Watch

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--binary',type=Path,required=True)
parser.add_argument('--settings',type=Path,required=True)
args=parser.parse_args()
configured=json.loads(args.settings.read_text(encoding='utf-8'))['ai']
with tempfile.TemporaryDirectory(prefix='dk2b-grounding-proof-') as temp:
    agent=Agent(args.binary.resolve(),Path(temp));ws=None
    cfg=json.loads((agent.data/'config.json').read_text())
    cfg['ai']={**configured,'enabled':True,'max_tokens':2048,'tools_enabled':True,'disable_thinking':True}
    (agent.data/'config.json').write_text(json.dumps(cfg))
    knowledge=agent.data/'knowledge';knowledge.mkdir()
    for source in (args.settings.parent/'knowledge').glob('*.json'):shutil.copyfile(source,knowledge/source.name)
    items=json.loads((knowledge/'items.json').read_text(encoding='utf-8'))
    expected=items['desolator']['cost']
    try:
        agent.start()
        state=packet(clock=289)
        state['hero']['name']='npc_dota_hero_sniper'
        state['player']['gold']=1456
        state['items']={'slot0':{'name':'item_wraith_band','cooldown':0}}
        match=agent.ingest(state)['match_id']
        ws=Watch(agent.port)
        ws.send('ask_ai',{'match_id':match,'question':'стоит купить дезолятор? Укажи его полную стоимость по справочнику.'})
        deadline=time.monotonic()+90
        while time.monotonic()<deadline:
            with closing(sqlite3.connect(agent.db_path)) as db:
                row=db.execute('select status,answer,error,tool_trace from ai_requests order by rowid desc limit 1').fetchone()
            if row and row[0] in ('completed','failed','cancelled'):
                print(json.dumps({'status':row[0],'answer':row[1],'error':row[2],'expected_cost_from_cache':expected,'synthetic_match_only':True},ensure_ascii=False,indent=2))
                require(row[0]=='completed',str(row[2]))
                normalized=row[1].replace(' ','').replace('\u00a0','').replace(',','')
                require(str(expected) in normalized,'Model did not report the grounded cost')
                require('браслет' not in row[1].lower(),'Model mistranslated Wraith Band')
                require('бустер' not in row[1].lower() and 'неактив' not in row[1].lower(),'Model invented activation requirement')
                break
            time.sleep(.15)
        else:raise AssertionError('Real model grounding diagnostic exceeded 90 seconds')
    finally:
        if ws:ws.close()
        if agent.process is not None and agent.process.poll() is None:agent.stop()

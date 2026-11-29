"""Build native Codex/Claude JSONL fixtures for recorder and report server tests."""
import json
import os
import subprocess


def build_cli_fixture(folder):
    envelope_tool=json.dumps({'answer':'','tool_calls':[{'name':'current_state','arguments':{}}]},ensure_ascii=False)
    envelope_answer=json.dumps({'answer':'CLI ответ готов','tool_calls':[]},ensure_ascii=False)
    def codex(text,kind='item.completed'):return json.dumps({'type':kind,'item':{'type':'agent_message','text':text}},ensure_ascii=False)
    def claude(text):return json.dumps({'type':'assistant','message':{'content':[{'type':'text','text':text}]}},ensure_ascii=False)
    def result(text):return json.dumps({'type':'result','result':text,'is_error':False},ensure_ascii=False)
    source='''use std::io::{Read,Write};
    fn main(){
     let args:Vec<_>=std::env::args().collect();let codex=args.iter().any(|a|a=="exec");
     assert!(args.iter().any(|a|a==if codex{"--json"}else{"--output-format"}));
     let mut input=String::new();std::io::stdin().read_to_string(&mut input).unwrap();
     if !input.contains("dk2b_overlay_plan") {
      let dir=std::env::var_os("DK2B_CLI_FIXTURE_DIR").expect("missing capture directory");
      let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
      let name=format!("{}-{}-{now}.txt",if codex{"codex"}else{"claude"},std::process::id());
      std::fs::write(std::path::Path::new(&dir).join(name),&input).unwrap();
     }
     if input.contains("fixture_fail") {eprintln!("fixture authentication failed");std::process::exit(7);}
     if input.contains("fixture_cancel") {
      println!("{}",if codex{r#"CODEX_PARTIAL"#}else{r#"CLAUDE_PARTIAL"#});
      std::io::stdout().flush().unwrap();std::thread::sleep(std::time::Duration::from_secs(120));return;
     }
     let done=input.contains("tool_call_id");
     if done && input.contains("fixture_stream") {
      println!("{}",if codex{r#"CODEX_PARTIAL"#}else{r#"CLAUDE_PARTIAL"#});
      std::io::stdout().flush().unwrap();std::thread::sleep(std::time::Duration::from_millis(1000));
     }
     if codex{println!("{}",if done{r#"CODEX_DONE"#}else{r#"CODEX_TOOL"#});}
     else{println!("{}",if done{r#"CLAUDE_DONE"#}else{r#"CLAUDE_TOOL"#});println!("{}",if done{r#"RESULT_DONE"#}else{r#"RESULT_TOOL"#});}
    }
    '''
    values={'CODEX_PARTIAL':codex('{"answer":"CLI partial','item.updated'),'CLAUDE_PARTIAL':json.dumps({'type':'stream_event','event':{'delta':{'text':'{"answer":"CLI partial'}}}), 'CODEX_DONE':codex(envelope_answer),'CODEX_TOOL':codex(envelope_tool),'CLAUDE_DONE':claude(envelope_answer),'CLAUDE_TOOL':claude(envelope_tool),'RESULT_DONE':result(envelope_answer),'RESULT_TOOL':result(envelope_tool)}
    for key,value in values.items():source=source.replace(key,value)
    folder.mkdir(parents=True,exist_ok=True)
    (folder/'fixture.rs').write_text(source,encoding='utf-8')
    exe=folder/('fixture.exe' if os.name=='nt' else 'fixture')
    subprocess.run(['rustc',str(folder/'fixture.rs'),'-o',str(exe)],check=True,capture_output=True)
    return exe

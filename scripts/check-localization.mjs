import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const assets = path.join(root, 'rust/locales/assets');
const catalogs = new Map(fs.readdirSync(assets).filter(f=>f.endsWith('.tsv')).map(file=>[
  file.slice(0,-4), new Map(fs.readFileSync(path.join(assets,file),'utf8').trimEnd().split(/\r?\n/).map(line=>line.split('\t')))
]));
const english=catalogs.get('en');
const errors=[];
function walk(dir){return fs.readdirSync(dir,{withFileTypes:true}).flatMap(e=>e.isDirectory()?walk(path.join(dir,e.name)):[path.join(dir,e.name)]).filter(p=>p.endsWith('.rs'));}
for(const file of [...walk(path.join(root,'rust/app/src')),...walk(path.join(root,'rust/reports-web/src')),...walk(path.join(root,'rust/dota-review/src'))]){
  if(file.includes('tests'))continue;
  const source=fs.readFileSync(file,'utf8').split('#[cfg(test)]')[0];
  for(const match of source.matchAll(/(?:\.text\(|\.format\(|localized_format!\([^,]+,|\btr\([^,]+,)\s*("(?:\\.|[^"\\])*")/gs)){
    const key=JSON.parse(match[1]);
    if(!english.has(key))errors.push(`${path.relative(root,file)}: unregistered key ${JSON.stringify(key)}`);
  }
  // Product names, technical names, shortcuts and address examples are deliberately language-neutral.
  for(const match of source.matchAll(/(?:\.(?:label|button|small_button|weak|heading|strong|hint_text|on_hover_text|collapsing)|RichText::new|Button::new|Window::new|CollapsingHeader::new)\s*\(\s*("(?:\\.|[^"\\])*")/gs)){
    const text=JSON.parse(match[1]);
    if(/[A-Za-zА-Яа-я\u3040-\u9fff]{2}/.test(text)&&!['DK2B','BUDDY','ID','Alt+D','Alt+I'].includes(text)&&!/^https?:\/\//.test(text))errors.push(`${path.relative(root,file)}: hardcoded UI text ${JSON.stringify(text)}`);
  }
}
for(const [code,map]of catalogs)for(const key of english.keys())if(!map.has(key))errors.push(`${code}: missing ${key}`);
if(errors.length){console.error(errors.join('\n'));process.exitCode=1;}else console.log(`${catalogs.size} catalogs, ${english.size} keys; UI lookups and static controls are registered.`);

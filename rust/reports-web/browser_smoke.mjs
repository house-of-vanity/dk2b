// Live-browser smoke for the report receiver. Pass a URL ending in #<report UUID>.
import { parseArgs } from "node:util";
import { spawn, spawnSync } from "node:child_process";
import { access, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import os from "node:os";
import assert from "node:assert/strict";
import { setTimeout as wait } from "node:timers/promises";

// Node 20 exposes the native WebSocket behind this flag; newer Node needs no flag.
if (typeof WebSocket === "undefined") {
    const child = spawnSync(process.execPath, ["--experimental-websocket", ...process.argv.slice(1)], {stdio:"inherit"});
    process.exit(child.status ?? 1);
}
const { values: opt } = parseArgs({ options: Object.fromEntries(
    ["url", "packet-id", "clock", "hero", "browser", "screenshots", "expect-pending"].map(k => [k, {type:"string"}])) });
for (const name of ["url", "packet-id", "clock", "hero"]) {
    if (!opt[name]) throw Error(`Missing --${name}`);
}
const address = new URL(opt.url);
assert(["localhost", "127.0.0.1", "[::1]"].includes(address.hostname), "Run against a local test receiver");
assert(/^[\da-f-]{36}$/i.test(address.hash.slice(1)), "Expected a report UUID in the URL fragment");
const candidates = [
    opt.browser, process.env.CHROME_BIN,
    path.join(process.env.ProgramFiles || "", "Google/Chrome/Application/chrome.exe"),
    path.join(process.env["ProgramFiles(x86)"] || "", "Microsoft/Edge/Application/msedge.exe"),
    "/usr/bin/chromium", "/usr/bin/google-chrome",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].filter(Boolean);
let executable;
for (const candidate of candidates) {
    try {await access(candidate); executable=candidate; break;} catch {}
}
if (!executable) throw Error("Set CHROME_BIN to a Chrome, Chromium or Edge executable");
const profile = await mkdtemp(path.join(os.tmpdir(),"dk2b-report-browser-"));
const proc = spawn(executable, ["--headless=new", "--remote-debugging-port=0",
    "--remote-debugging-address=127.0.0.1", `--user-data-dir=${profile}`, "--no-first-run",
    "--no-default-browser-check","--disable-sync", "--disable-extensions", "--disable-component-update",
    "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "about:blank"],
    {stdio:"ignore",windowsHide:true});
const exited = new Promise(resolve => proc.once("exit",resolve));
let ws;
try {
    let target;
    for(let i=0;i<150 && !target;i++){
        try {
            const [port] = (await readFile(path.join(profile,"DevToolsActivePort"),"utf8")).split(/\r?\n/);
            const pages=await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
            target=pages.find(p=>p.type==="page")?.webSocketDebuggerUrl;
        } catch {}
        if (!target) await wait(100);
    }
    assert(target,"Browser did not expose its local test session");
    ws=new WebSocket(target);
    await new Promise((resolve,reject)=>{ws.onopen=resolve;ws.onerror=reject;});
    let seq=0;
    const pending=new Map(), errors=[], packets=[]; let reviewLoaded=false;
    ws.onmessage=e=>{
        const msg=JSON.parse(e.data);
        const promise=pending.get(msg.id);
        if(promise){
            pending.delete(msg.id);
            if(msg.error) promise.reject(Error(msg.error.message)); else promise.resolve(msg.result);
        }
        if(msg.method==="Runtime.exceptionThrown") {
            const details=msg.params.exceptionDetails;
            errors.push(details.exception?.description || details.text);
        }
        if(msg.method==="Network.responseReceived") {
            const r=msg.params.response;
            if(r.url.includes("/packets/")) packets.push({url:new URL(r.url),status:r.status});
            if(r.url.endsWith("/review") && r.status===200) reviewLoaded=true;
        }
    };
    function cdp(method,params={}) {
        const id=++seq;
        return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});ws.send(JSON.stringify({id,method,params}));});
    }
    await cdp("Runtime.enable"); await cdp("Page.enable"); await cdp("Network.enable");
    await cdp("Network.setCacheDisabled",{cacheDisabled:true});
    const seconds=Number(opt.clock);
    const t=Math.abs(Math.trunc(seconds));
    const expectedTime=(seconds<0?"−":"")+Math.floor(t/60)+":"+String(t%60).padStart(2,"0");
    const expectedHero=opt.hero.replace(/^npc_dota_hero_/,"").replaceAll("_"," ").toLowerCase();
    const manifest = await (await fetch(new URL("/api/reports/" + address.hash.slice(1), address))).json();
    const timed = manifest.packets.filter(p => p.clock != null).sort((a,b) => a.clock-b.clock || a.id-b.id);
    // Locate the painted thumb on the actual canvas at either viewport width.
    async function track() {
        const {data} = await cdp("Page.captureScreenshot", {format:"png"});
        const result = await cdp("Runtime.evaluate", {awaitPromise:true, returnByValue:true,
            expression:`(async () => {
                const png = Uint8Array.from(atob("${data}"), c=>c.charCodeAt(0));
                const img = await createImageBitmap(new Blob([png], {type:"image/png"}));
                const ctx = new OffscreenCanvas(img.width,img.height).getContext("2d");
                ctx.drawImage(img,0,0);
                const pixels = ctx.getImageData(0,0,img.width,img.height).data;
                const color = (x,y) => {
                    const i = 4*(y*img.width+x);
                    return pixels[i]*65536 + pixels[i+1]*256 + pixels[i+2];
                };
                const thumb = 0xcddfe5;
                for(let y=8; y<img.height-8; y++) for(let x=3; x<img.width-3; x++) {
                    if(color(x,y)!==thumb || color(x,y-5)!==thumb || color(x,y+5)!==thumb) continue;
                    const cy = y+1;
                    const bg = color(x+8,cy-7);
                    let left=x, right=x;
                    while(left>0 && color(left-1,cy)!==bg) left--;
                    while(right+1<img.width && color(right+1,cy)!==bg) right++;
                    if(right-left>90) return {left,right,y:cy};
                }
            })()`});
        assert(result.result.value, "Timeline track missing");
        return result.result.value;
    }
    async function pointer(type,x,y,buttons) {
        await cdp("Input.dispatchMouseEvent",{type,x,y,button:type==="mouseMoved"?"none":"left",buttons,clickCount:1});
    }
    async function expectFrame(expectedClock) {
        const packet = timed.findLast(p=>p.clock<=expectedClock) || timed[0];
        for(let i=0;i<80;i++) {
            const {result} = await cdp("Runtime.evaluate",{expression:'document.querySelector("canvas").getAttribute("aria-label")'});
            const response = packets.at(-1);
            if(result.value?.endsWith("#"+packet.id) && response?.status===200 &&
                response.url.pathname.endsWith("/packets/"+packet.id) &&
                Number(response.url.searchParams.get("clock"))===expectedClock) return;
            await wait(60);
        }
        assert.fail("Timeline did not load packet "+packet.id+" at "+expectedClock+"; last response "+packets.at(-1)?.url);
    }
    let pendingSeen=false;
    for(const [width,height] of [[1920,980],[1190,800],[390,710]]){
        packets.length=0; reviewLoaded=false;
        await cdp("Emulation.setDeviceMetricsOverride",{width,height,deviceScaleFactor:1,mobile:false});
        // Leaving the document ensures both sizes independently restore the bookmarked packet.
        await cdp("Page.navigate",{url:"about:blank"});
        await cdp("Page.navigate",{url:address.href});
        let lastState={},ok=false;
        for(let i=0;i<220;i++){
            await wait(120);
            const data=await cdp("Runtime.evaluate",{expression:`({
                title:document.title, started:!document.getElementById("startup"),
                canvasWidth:document.querySelector("canvas")?.getBoundingClientRect().width,
                canvasHeight:document.querySelector("canvas")?.getBoundingClientRect().height,
                scrollWidth:document.documentElement.scrollWidth, rendered:document.querySelector("canvas")?.getAttribute("aria-label"),
                status:document.getElementById("startup")?.textContent
            })`,returnByValue:true});
            lastState=data.result.value || {};
            if(opt["expect-pending"] && !pendingSeen && /Queued for processing|Processing report/.test(lastState.rendered || "")) {
                assert.equal(packets.length,0,"Pending report requested a snapshot prematurely");
                assert.equal(reviewLoaded,false,"Pending report requested review index prematurely");
                pendingSeen=true;
                if(opt.screenshots){
                    const image=await cdp("Page.captureScreenshot",{format:"png"});
                    await writeFile(path.join(opt.screenshots,"reports-pending.png"),Buffer.from(image.data,"base64"));
                }
            }
            const right=packets.some(r=>r.status===200 &&
                r.url.pathname.endsWith("/packets/"+opt["packet-id"]) &&
                Number(r.url.searchParams.get("clock"))===seconds);
            if(lastState.started && right && reviewLoaded && lastState.rendered?.endsWith("#"+opt["packet-id"]) && lastState.title.toLowerCase().startsWith(expectedHero+" · "+expectedTime)) {
                ok=true; break;
            }
            if(errors.length) break;
        }
        assert(ok,JSON.stringify({width,lastState,packets,errors}));
        assert.equal(Math.round(lastState.canvasWidth),width);
        assert.equal(Math.round(lastState.canvasHeight),height);
        assert.equal(lastState.scrollWidth,width);
        if(opt.screenshots){
            await wait(300);
            const image=await cdp("Page.captureScreenshot",{format:"png"});
            await writeFile(path.join(opt.screenshots,`reports-${width}.png`),Buffer.from(image.data,"base64"));
        }
        if(timed[0].clock < timed.at(-1).clock){
            const {left,right,y} = await track();
            await pointer("mousePressed",right,y,1);
            await pointer("mouseReleased",right,y,0);
            await expectFrame(timed.at(-1).clock);
            await pointer("mousePressed",right,y,1);
            await pointer("mouseMoved",Math.round((left+right)/2),y,1);
            await pointer("mouseMoved",left,y,1);
            await pointer("mouseReleased",left,y,0);
            await expectFrame(timed[0].clock);
            const low=timed[0].clock, high=timed.at(-1).clock;
            const events=(manifest.timeline.events || []).filter(e=>e.clock>=low && e.clock<=high);
            const xOf=e=>Math.max(left+15,Math.min(right-15,left+(right-left)*(e.clock-low)/(high-low)));
            const mark=events.find(e=>e.clock>low && events.every(s=>s===e || Math.abs(xOf(s)-xOf(e))>32));
            if(mark){
                const x=Math.round(xOf(mark));
                await pointer("mousePressed",x,y-17,1);
                await pointer("mouseReleased",x,y-17,0);
                await expectFrame(mark.clock);
            }
        }
        console.log(`PASS browser ${width}×${height}: ${lastState.title}, packet ${opt["packet-id"]}`);
    }
    if(opt["expect-pending"]) assert(pendingSeen,"Browser never displayed the queued/processing report");
    assert.equal(errors.length,0,errors.join("\n"));
} finally {
    if (ws && ws.readyState===WebSocket.OPEN) ws.close();
    proc.kill();
    await Promise.race([exited, wait(2500)]);
    assert.equal(path.dirname(path.resolve(profile)),path.resolve(os.tmpdir()));
    assert(path.basename(profile).startsWith("dk2b-report-browser-"));
    await rm(profile,{recursive:true,force:true,maxRetries:4,retryDelay:150});
}

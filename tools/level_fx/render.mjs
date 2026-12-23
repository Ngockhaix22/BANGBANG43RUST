// Called by build.py: draws every one-frame movie with Ruffle and saves each effect as one transparent PNG, five frames a row.
import {spawn} from 'child_process';import fs from 'fs';import os from 'os';import path from 'path';
const [dir,server]=process.argv.slice(2),jobs=JSON.parse(fs.readFileSync(path.join(dir,'jobs.json'))),sleep=ms=>new Promise(r=>setTimeout(r,ms));
const profile=fs.mkdtempSync(path.join(os.tmpdir(),'lvfx-'));
const chrome=spawn('C:/Program Files/Google/Chrome/Application/chrome.exe',['--headless=new','--remote-debugging-port=9477','--user-data-dir='+profile,'--no-first-run','--disable-renderer-backgrounding','--disable-backgrounding-occluded-windows','about:blank'],{stdio:'ignore'});
try{
  let tab;for(let i=0;i<60&&!tab;i++){await sleep(200);try{tab=(await(await fetch('http://127.0.0.1:9477/json')).json()).find(t=>t.type==='page')}catch{}}
  const ws=new WebSocket(tab.webSocketDebuggerUrl);await new Promise(r=>ws.onopen=r);let id=0;const wait=new Map();
  ws.onmessage=e=>{const m=JSON.parse(e.data);wait.get(m.id)?.(m.result??m)};
  const cdp=(method,params={})=>new Promise((r,no)=>{const t=setTimeout(()=>no(Error('timeout: '+method)),12000);wait.set(++id,v=>{clearTimeout(t);r(v)});ws.send(JSON.stringify({id,method,params}))});
  const run=async x=>{const r=await cdp('Runtime.evaluate',{expression:`(async()=>{${x}})()`,awaitPromise:true,returnByValue:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description);return r.result?.value};
  await cdp('Page.enable');await cdp('Emulation.setDeviceMetricsOverride',{width:1400,height:900,deviceScaleFactor:1,mobile:false});
  await cdp('Emulation.setDefaultBackgroundColorOverride',{color:{r:0,g:0,b:0,a:0}});
  await cdp('Page.navigate',{url:server+'/html5/m82_swf_player.js'});await sleep(800);
  for(const job of jobs){
    console.log('effect',job.n,job.swf.length,'frames');
    await run(`const m=await import('/html5/m82_swf_player.js');const ruffle=await m.loadLocalRuffleRuntime();document.body.replaceChildren();document.body.style.cssText='margin:0;background:transparent';
      const job=${JSON.stringify(job)};await Promise.all(job.swf.map(async(b,i)=>{const p=ruffle.createPlayer();p.style.cssText='position:absolute;left:'+(i%5)*job.w+'px;top:'+Math.floor(i/5)*job.h+'px;width:'+job.w+'px;height:'+job.h+'px;background:transparent';document.body.append(p);
        await p.ruffle(1).load({data:Uint8Array.from(atob(b),c=>c.charCodeAt(0)),swfFileName:'f.swf',publicPath:'/html5/vendor_m82/ruffle-0.7.1/',autoplay:'on',unmuteOverlay:'hidden',splashScreen:false,contextMenu:'off',polyfills:false,wmode:'transparent',letterbox:'off',scale:'showAll',salign:'LT',quality:'best',logLevel:'error'})}));`);
    await sleep(1500);
    const shot=await cdp('Page.captureScreenshot',{format:'png',clip:{x:0,y:0,width:5*job.w,height:Math.ceil(job.swf.length/5)*job.h,scale:1}});
    fs.writeFileSync(path.join(dir,`${job.n}.png`),Buffer.from(shot.data,'base64'));
    await run(`const m=await import('/html5/m82_swf_player.js');document.querySelectorAll('body>*').forEach(p=>m.destroyLocalRufflePlayer(p))`);
  }
  ws.close();
}finally{chrome.kill();await sleep(600);fs.rmSync(profile,{recursive:true,force:true,maxRetries:5,retryDelay:300})}

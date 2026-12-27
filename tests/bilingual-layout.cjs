const fs=require('node:fs'),os=require('node:os'),path=require('node:path'),http=require('node:http'),{spawn,execFileSync}=require('node:child_process');
const root=path.join(__dirname,'..');
const baseline=process.env.MADIFY_BASELINE_REF;
const src=baseline?execFileSync('git',['show',baseline+':src/translate.rs'],{cwd:root,encoding:'utf8'}):fs.readFileSync(path.join(root,'src/translate.rs'),'utf8');
const bridge=src.split('const BRIDGE_JS: &str = r###"')[1].split('"###;')[0].replace('__MADIFY_TR_CFG__',JSON.stringify({tl:'zh-CN',quick:false,dark:false,langs:[],fail:'error'}));
const html=`<!doctype html><html><head><meta charset="utf-8"><style>
body {font:18px Arial,sans-serif;width:700px;margin:20px} p{margin:12px 0;line-height:24px}
#float span{float:left;width:300px;height:42px}
#shifted{padding-bottom:60px} #shifted span{display:block;position:relative;top:45px}
#impossible span{display:block;position:relative;top:150px}
#clamp{height:24px;overflow:hidden}
#dynamic {padding-bottom:60px} #dynamic.shift span{display:block;position:relative;top:45px}
</style></head><body><main>
<p id="normal"><span>Normal research summary.</span></p>
<p id="float"><span>Floating source line.</span></p><p style="clear:both">Next normal paragraph.</p>
<p id="shifted"><span>Visually shifted source line.</span></p>
<p id="clamp"><span>Clipped search result title.</span></p>
<p id="dynamic"><span>Dynamic search result snippet.</span></p>
<p id="impossible"><span>Displaced source that cannot be paired safely.</span></p>
</main><pre id="report">PENDING</pre>
<script>let handle;window.chrome=window.chrome||{};window.chrome.webview={addEventListener(_,f){handle=f},postMessage(m){if(m.kind==='batch')setTimeout(()=>handle({data:{__madify_tr:true,kind:'batch',rid:m.rid,gen:m.gen,doc:m.doc,items:m.texts.map(t=>'译文：'+t)}}),5)}};</script>
<script>${bridge.replaceAll('</script','<\\/script')}</script>
<script>
const cmd=(cmd,p={})=>handle({data:{__madify_tr:true,cmd,...p}});
const find=id=>{let e=document.getElementById(id);let c=e.querySelector('[data-madify-bilingual]');if(!c&&e.nextElementSibling?.matches('[data-madify-bilingual]'))c=e.nextElementSibling;return c;};
const below=id=>{let src=document.querySelector('#'+id+' span'),c=find(id);if(!src||!c)return false;let r=document.createRange();r.selectNodeContents(src);let bottom=Math.max(...Array.from(r.getClientRects()).map(x=>x.bottom));return c.getBoundingClientRect().top>=bottom-2&&c.textContent.includes(src.textContent);};
const check={};cmd('translate',{tl:'zh-CN',bilingual:true});
setTimeout(()=>{for(const id of ['normal','float','shifted','clamp','dynamic'])check[id]=below(id);check.shiftedSibling=find('shifted')?.parentElement===document.getElementById('shifted').parentElement;check.unsafeOmitted=!find('impossible');document.getElementById('dynamic').classList.add('shift');},400);
setTimeout(()=>{check.dynamicRepaired=below('dynamic');cmd('restore');check.restored=document.querySelectorAll('[data-madify-bilingual]').length===0&&document.querySelector('#shifted span').textContent==='Visually shifted source line.';document.getElementById('report').textContent=JSON.stringify(check);},1200);
</script></body></html>`;
const candidates=[process.env.MADIFY_CHROMIUM,process.env['ProgramFiles(x86)']&&path.join(process.env['ProgramFiles(x86)'],'Microsoft','Edge','Application','msedge.exe'),process.env.PROGRAMFILES&&path.join(process.env.PROGRAMFILES,'Google','Chrome','Application','chrome.exe')].filter(Boolean);
const browser=candidates.find(x=>fs.existsSync(x));if(!browser)throw Error('Set MADIFY_CHROMIUM to a local Chromium browser executable.');
const profile=fs.mkdtempSync(path.join(os.tmpdir(),'madify-layout-test-'));
const server=http.createServer((q,r)=>{r.writeHead(200,{'Content-Type':'text/html; charset=utf-8'});r.end(html)});
server.listen(0,'127.0.0.1',()=>{
 const url='http://127.0.0.1:'+server.address().port;
 const proc=spawn(browser,['--headless=new','--disable-gpu','--disable-background-networking','--disable-sync','--no-first-run','--no-default-browser-check','--disable-extensions','--user-data-dir='+profile,'--window-size=900,720','--virtual-time-budget=2400','--dump-dom',url],{windowsHide:true});
 let out='',err='';
 proc.stdout.on('data',d=>out+=d);proc.stderr.on('data',d=>err+=d);
 const tm=setTimeout(()=>{proc.kill();},30000);
 proc.on('close',code=>{clearTimeout(tm);server.close();
  const base=path.resolve(os.tmpdir()),target=path.resolve(profile);if(path.dirname(target)===base&&path.basename(target).startsWith('madify-layout-test-')){try{fs.rmSync(target,{recursive:true,force:true,maxRetries:2,retryDelay:100})}catch{}}
  const match=out.match(/<pre id="report">([^<]+)<\/pre>/);
  if(!match||code){console.error('Layout test failed to run',code,err.slice(-1200));process.exitCode=1;return;}
  const results=JSON.parse(match[1]);console.log(JSON.stringify(results));if(!Object.values(results).every(Boolean))process.exitCode=1;
 });
});

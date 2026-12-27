const fs=require('fs');
const assert=require('node:assert/strict');
const path=require('node:path');
const {JSDOM}=require('jsdom');
const src=fs.readFileSync(path.join(__dirname,'../src/translate.rs'),'utf8');
const bridge=src.split('const BRIDGE_JS: &str = r###"')[1].split('"###;')[0].replace('__MADIFY_TR_CFG__',JSON.stringify({tl:'zh-CN',quick:false,dark:false,langs:[],fail:'error'}));
const html='<html><head><title>Alloys</title></head><body><main><h1>Materials science</h1><p id="p">Molybdenum <a href="/alloy">alloys</a> exhibit <em>high</em> strength.</p><p id="p2">This is a second paragraph.</p><div id="plain">A generic text block.</div><p id="same">中文</p><pre id="code">ignore code</pre><div contenteditable id="edit">private text</div><nav>navigation links</nav><button>button label</button></main></body></html>';
const dom=new JSDOM(html,{url:'https://example.com/',runScripts:'outside-only',pretendToBeVisual:true});
const w=dom.window,d=w.document;
w.HTMLElement.prototype.getClientRects=function(){return [{width:500,height:30}]};
w.HTMLElement.prototype.getBoundingClientRect=function(){return {top:10,bottom:40,width:500,height:30}};
if(!w.CSSStyleSheet.prototype.replaceSync)w.CSSStyleSheet.prototype.replaceSync=function(){};
const requests=[],states=[];
let handler,delay=5,shadow,quickFail=false;
const attach=w.Element.prototype.attachShadow;
w.Element.prototype.attachShadow=function(opts){const r=attach.call(this,opts);if(this.id==='__madify_tr_host__')shadow=r;return r;};
w.chrome={webview:{addEventListener(type,fn){handler=fn},postMessage(m){
 if(m.kind==='state'){states.push(m);return;}
 if(m.kind==='quick'){
   requests.push(m);
   const ms=m.text==='old selection'?100:10;
   const result=quickFail?{err:'HTTP 429'}:{res:{text:'译词['+m.text+']',src:'en',tl:m.tl,phonetic:'test',dict:[{pos:'noun',terms:['术语']}]}};
   setTimeout(()=>handler({data:{__madify_tr:true,kind:'quick',rid:m.rid,gen:m.gen,doc:m.doc,...result}}),ms);return;
 }
 if(m.kind==='batch'){requests.push(m);setTimeout(()=>handler({data:{__madify_tr:true,kind:'batch',rid:m.rid,gen:m.gen,doc:m.doc,items:m.texts.map(t=>t==='中文'?t:'译文['+t+']')}}),delay);}
}}};
w.eval(bridge);
const cmd=(cmd,params={})=>handler({data:{__madify_tr:true,cmd,...params}});
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const until=async (predicate,ms=4000)=>{const end=Date.now()+ms;while(Date.now()<end){if(predicate())return;await wait(50);}assert(predicate(),'timed out waiting for dynamic translation');};
const cards=()=>[...d.querySelectorAll('[data-madify-bilingual]')];
(async()=>{
 const link=d.querySelector('#p a');
 cmd('translate',{tl:'zh-CN',bilingual:true}); await wait(80);
 assert.equal(cards().length,4,'one per block; target-language, editable and controls skipped');
 assert.equal(d.querySelector('#p a'),link);
 assert.equal(d.querySelector('#p a').textContent,'alloys');
 assert.equal(d.querySelector('#p [data-madify-bilingual]').textContent,'译文[Molybdenum alloys exhibit high strength.]');
 assert.equal(d.title,'Alloys');
 assert(!requests.some(r=>r.texts.some(t=>/private text|ignore code|navigation links|button label/.test(t))));
 assert.equal(states.at(-1).bilingual,true);
 const n=d.createElement('p');n.id='dynamic';n.textContent='New paragraph';d.querySelector('main').appendChild(n);
 await until(()=>n.querySelector('[data-madify-bilingual]')?.textContent==='译文[New paragraph]');
 d.querySelector('#p2').firstChild.nodeValue='Changed paragraph';
 await until(()=>d.querySelector('#p2 [data-madify-bilingual]')?.textContent==='译文[Changed paragraph]');
 assert.equal(d.querySelectorAll('#p [data-madify-bilingual]').length,1);
 cmd('restore');await wait(20);assert.equal(cards().length,0);assert.equal(link.textContent,'alloys');assert.equal(d.querySelector('#p2').textContent,'Changed paragraph');
 cmd('translate',{tl:'en',bilingual:false});await wait(80);assert.equal(cards().length,0);assert.notEqual(link.textContent,'alloys');
 cmd('translate',{tl:'zh-CN',bilingual:true});await wait(80);assert.equal(link.textContent,'alloys');assert.equal(cards().length,5);
 cmd('restore'); const beforeAI=requests.length; cmd('translate',{tl:'zh-CN',bilingual:true,session:42,batchSize:1}); await wait(180); assert(cards().length>=5); assert(requests.slice(beforeAI).every(r=>r.session===42&&r.texts.length===1)); cmd('restore');delay=100;const n2=d.createElement('p');n2.textContent='Delayed result';d.querySelector('main').append(n2);cmd('translate',{tl:'de',bilingual:true});cmd('restore');await wait(180);assert.equal(cards().length,0,'stale responses ignored on restore');
 // The same per-document identifier used by batch replies must be sent for quick lookups.
 cmd('config',{tl:'zh-CN',quick:true});
 cmd('quick',{text:'recrystallization',x:10,y:10});await wait(60);
 assert.equal(shadow.querySelector('.main').textContent,'译词[recrystallization]');
 assert.equal(shadow.querySelector('.terms').textContent,'术语');
 const quick=requests.at(-1);assert.equal(quick.kind,'quick');assert(quick.doc);assert.equal(quick.session,0);
 const star=shadow.querySelector('button[aria-label="收藏到欧路生词本"]');assert(star,'English lookup has Eudic star');const beforeStar=requests.length;star.click();assert.equal(requests.length,beforeStar,'synthetic web clicks cannot request saving');
 cmd('quick',{text:'old selection',x:10,y:10});cmd('quick',{text:'new selection',x:10,y:10});await wait(140);
 assert.equal(shadow.querySelector('.main').textContent,'译词[new selection]','late result does not overwrite newer selection');
 assert(!shadow.querySelector('button[aria-label="收藏到欧路生词本"]'),'no word favorite for sentences');
 quickFail=true;cmd('quick',{text:'failure',x:10,y:10});await wait(40);
 assert(shadow.querySelector('.err').textContent.includes('429'));quickFail=false;
 cmd('quick',{text:'old selection',x:10,y:10});cmd('restore');await wait(130);
 assert.equal(shadow.querySelector('.card').style.display,'none');
 // Simulate selecting a word, then clicking the floating translation button.
 const range=d.createRange();range.selectNodeContents(d.querySelector('#p2'));range.getBoundingClientRect=()=>({left:10,right:40,top:10,bottom:40,width:30,height:30});
 w.Range.prototype.getBoundingClientRect=()=>({left:10,right:40,top:10,bottom:40,width:30,height:30});
 w.getSelection().removeAllRanges();w.getSelection().addRange(range);
 d.querySelector('#p2').dispatchEvent(new w.MouseEvent('mouseup',{bubbles:true}));await wait(35);
 assert.equal(shadow.querySelector('.btn').style.display,'flex');
 shadow.querySelector('.btn').click();await wait(50);
 assert.equal(shadow.querySelector('.main').textContent,'译词[Changed paragraph]');
 cmd('restore');
 // Fixed-height and clamped text: safe sibling, no additional content inside original line clamp.
 const section=d.createElement('section');section.innerHTML='<div id="flow"><p id="fixed" style="height:20px;overflow:hidden">Clamped research title</p><p id="normal">Long normal paper paragraph</p><div id="flex" style="display:flex"><p id="item" style="height:20px;overflow:hidden">Unsafe fixed flex child</p></div><div id="multi" style="height:40px;overflow:hidden"><p>First card title</p><p>Second card title</p></div><a id="linkwrap" href="/paper"><h3>Clickable article title</h3></a></div>';
 d.querySelector('main').append(section);delay=5;
 cmd('translate',{tl:'zh-CN',bilingual:true});await wait(250);
 const fixed=d.querySelector('#fixed'),normal=d.querySelector('#normal'),linkwrap=d.querySelector('#linkwrap');
 assert.equal(fixed.querySelector('[data-madify-bilingual]'),null);
 assert.equal(fixed.nextElementSibling.textContent,'译文[Clamped research title]');
 assert.equal(normal.querySelector('[data-madify-bilingual]').textContent,'译文[Long normal paper paragraph]');
 assert.equal(d.querySelector('#flex [data-madify-bilingual]'),null);
 assert.equal(d.querySelector('#multi [data-madify-bilingual]'),null);
 assert.equal(linkwrap.querySelector('[data-madify-bilingual]'),null);
 assert.equal(linkwrap.nextElementSibling.textContent,'译文[Clickable article title]');
 assert.equal(fixed.style.height,'20px','host CSS untouched');
 assert.equal(fixed.nextElementSibling.style.getPropertyPriority('display'),'important');
 assert(!requests.at(-1).texts?.includes('Unsafe fixed flex child'));
 cmd('restore');await wait(30);assert.equal(cards().length,0);assert.equal(fixed.nextElementSibling,normal);assert.equal(linkwrap.getAttribute('href'),'/paper');
 console.log('PASS bilingual paragraphs, original nodes/links, skipped controls, dynamic update, modes, restore, stale suppression, quick selection/document identity, timeout/error UI, safe clamped/flex/link layout');
 dom.window.close();
})().catch(e=>{console.error(e);dom.window.close();process.exitCode=1;});

//! Translator for pages and selected text, using Google Translate. Written by PhamTriHien (Madify-Source PR #2).
//! Text is only sent to Google when the user asks for a translation, and the script is only added to a page at that
//! moment, unless quick translation is turned on.
use crate::google::http;
use crate::lang::{code, tr};
use std::sync::atomic::{AtomicUsize, Ordering};
use serde::Serialize;
use serde_json::{json, Value};

pub const TARGETS: [(&str, &str); 22] = [
    ("vi", "Tiếng Việt"),
    ("en", "English"),
    ("id", "Indonesia"),
    ("es", "Español"),
    ("zh-CN", "中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("ar", "العربية"),
    ("pt", "Português"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("tr", "Türkçe"),
    ("fa", "فارسی"),
    ("hi", "हिन्दी"),
    ("th", "ไทย"),
    ("ms", "Bahasa Melayu"),
    ("fil", "Filipino"),
];

const BATCH_MAX_ITEMS: usize = 32;
const BATCH_MAX_BYTES: usize = 6_000;
/// Requests served at the same time; a page must not be able to start unlimited threads.
const JOBS: usize = 4;
pub const QUICK_MAX_CHARS: usize = 4_000;
/// Native split pane can handle a long selection as many short requests.
pub const PDF_MAX_CHARS: usize = 16_000;

/// Recognize native PDF viewer frames as well as local and remote .pdf paths.
/// The latter covers local file URLs where JS cannot enter the built-in viewer.
pub fn is_pdf_url(url: &str) -> bool {
    let u=url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    u.ends_with(".pdf") || u.ends_with("%2epdf") ||
        u.starts_with("chrome-extension://mhjfbmdgcfjbbpaeojofohoefgiehjai/")
}
/// Break long selections at spaces when possible; never silently truncate the user's selection.
fn pdf_parts(text: &str, limit: usize) -> Vec<String> {
    let mut out=Vec::new();
    let mut remaining=text.trim();
    while !remaining.is_empty() {
        if remaining.len()<=limit {out.push(remaining.to_string());break;}
        let mut end=limit.min(remaining.len());
        while !remaining.is_char_boundary(end){end-=1;}
        if end==0{end=remaining.chars().next().unwrap().len_utf8();}
        // Prefer a complete sentence in the latter half, otherwise a word boundary.
        // Decimal points within values do not count as sentence ends.
        let prefix=&remaining[..end];
        let mut sentence=None;let mut space=None;
        for (i,c) in prefix.char_indices() {
            let after=i+c.len_utf8();
            if c.is_whitespace(){space=Some(i);}
            if (matches!(c,'。'|'！'|'？'|'；') ||
                (matches!(c,'.'|'!'|'?'|';') && remaining[after..].chars().next().is_some_and(char::is_whitespace)
                    && !(c=='.' && prefix[..i].split_whitespace().last().is_some_and(|w|!w.is_empty() && w.bytes().all(|b|b.is_ascii_digit())))))
                && after>=end/2 {sentence=Some(after);}
        }
        let cut=sentence.or(space.filter(|i|*i>=end/3)).filter(|i|*i>0).unwrap_or(end);
        out.push(remaining[..cut].trim().to_string());
        remaining=remaining[cut..].trim_start();
    }
    out.retain(|s|!s.is_empty());out
}
/// Native PDF selection route. Only a host context-menu action may invoke it.
/// The selected provider is used for every part; never fall back to a different service.
#[cfg(test)]
pub fn translate_pdf_selection(text: &str, cfg: Option<&crate::ai_translate::Config>) -> Result<String,String> {
    translate_pdf_selection_progress(text,cfg,None,QUICK_MAX_CHARS,|_,_,_|{})
}
/// Short independent requests give long selections visible progress and bounded cancellation.
pub fn translate_pdf_selection_progress(text:&str,cfg:Option<&crate::ai_translate::Config>,stop:Option<&std::sync::atomic::AtomicBool>,max:usize,mut progress:impl FnMut(usize,usize,&str))->Result<String,String>{
    if text.trim().is_empty() {return Err("请先选中 PDF 中可复制的文字".into());}
    if text.encode_utf16().count()>max {return Err(format!("选区过长，请分段选择（每次最多 {max} 字符）"));}
    let limit=if cfg.is_some_and(|c|c.is_local()){560}else if cfg.is_some(){800}else{1200};
    let parts=pdf_parts(text,limit);
    let total=parts.len();let mut translated=Vec::new();
    progress(0,total,"");
    for part in parts {
        if stop.is_some_and(|s|s.load(Ordering::Acquire)){return Err("已取消翻译".into());}
        let result=match cfg {
            Some(c) if c.is_baidu() => {
                let target=if crate::ai_translate::local_source_hint(text)=="zh-CN" {"en"}else{"zh-CN"};
                crate::ai_translate::translate_baidu(c,&part,target,stop)
            }
            Some(c) if c.is_local() => {
                let target=if crate::ai_translate::local_source_hint(text)=="zh-CN" {"en"}else{"zh-CN"};
                crate::ai_translate::translate_local(c,&part,target)
            }
            Some(c) => crate::ai_translate::translate(c,&[part]).and_then(|(v,_)|v.into_iter().next().ok_or("翻译为空".into())),
            None => translate_quick(&part,"zh-CN",true).map(|r|r.text),
        }?;
        if stop.is_some_and(|s|s.load(Ordering::Acquire)){return Err("已取消翻译".into());}
        translated.push(result);
        progress(translated.len(),total,&translated.join("\n\n"));
    }
    Ok(translated.join("\n\n"))
}


fn find(want: &str) -> Option<&'static str> {
    TARGETS.iter().find(|(c, _)| c.eq_ignore_ascii_case(want)).map(|(c, _)| *c)
}

/// Target language. Empty or unknown: same as Madify's interface.
pub fn valid_target(want: &str) -> &'static str {
    find(want).or_else(|| find(code())).or_else(|| find(code().split('-').next()?)).unwrap_or("en")
}

/// The language of the Windows region, English when it is not on the list.
fn windows_target() -> &'static str {
    let mut b = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut b) }.max(1) as usize;
    let name = String::from_utf16_lossy(&b[..n - 1]);
    find(&name).or_else(|| find(name.split('-').next()?)).unwrap_or("en")
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DictEntry {
    pub pos: String,
    pub terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuickRes {
    pub text: String,
    pub src: String,
    pub tl: String,
    pub phonetic: String,
    pub dict: Vec<DictEntry>,
}

pub(crate) fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn chunk_indices(texts: &[String], max_items: usize, max_bytes: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < texts.len() {
        let mut end = start;
        let mut bytes = 0usize;
        while end < texts.len() && end - start < max_items {
            let add = texts[end].len() + 3;
            if end > start && bytes + add > max_bytes {
                break;
            }
            bytes += add;
            end += 1;
        }
        ranges.push((start, end));
        start = end;
    }
    ranges
}

fn parse_batch(raw: &[u8], expected: usize) -> Result<(Vec<String>, String), String> {
    let v: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let arr = v.as_array().ok_or("invalid batch response")?;
    if arr.len() != expected {
        return Err(format!("batch count mismatch: expected {expected}, got {}", arr.len()));
    }
    let mut out = Vec::with_capacity(expected);
    let mut src = String::new();
    for item in arr {
        match item {
            Value::Array(pair) => {
                let tr = pair.first().and_then(Value::as_str).unwrap_or("").to_string();
                if src.is_empty() {
                    if let Some(s) = pair.get(1).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        src = s.to_string();
                    }
                }
                out.push(tr);
            }
            Value::String(s) => out.push(s.clone()),
            _ => return Err("unexpected batch item".into()),
        }
    }
    Ok((out, src))
}

fn split_ws(s: &str) -> (&str, &str, &str) {
    let trimmed_start = s.trim_start();
    let lead = &s[..s.len() - trimmed_start.len()];
    let core = trimmed_start.trim_end();
    let trail = &trimmed_start[core.len()..];
    (lead, core, trail)
}

pub fn translate_batch(texts: &[String], target: &str) -> Result<(Vec<String>, String), String> {
    let tl = valid_target(target);
    let mut out = texts.to_vec();
    let mut send_idx = Vec::new();
    let mut encoded = Vec::new();
    let mut affixes = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        let (lead, core, trail) = split_ws(t);
        if core.is_empty() {
            continue;
        }
        send_idx.push(i);
        encoded.push(form_encode(core));
        affixes.push((lead, trail));
    }
    if send_idx.is_empty() {
        return Ok((out, String::new()));
    }
    let url = format!("https://translate.googleapis.com/translate_a/t?client=gtx&sl=auto&tl={tl}");
    let mut detected = String::new();
    for (start, end) in chunk_indices(&encoded, BATCH_MAX_ITEMS, BATCH_MAX_BYTES) {
        let body = encoded[start..end].iter().map(|q| format!("q={q}")).collect::<Vec<_>>().join("&");
        let raw = http("POST", &url, "Content-Type: application/x-www-form-urlencoded; charset=utf-8", body.as_bytes())?;
        let (items, src) = parse_batch(&raw, end - start)?;
        if detected.is_empty() && !src.is_empty() {
            detected = src;
        }
        for ((pos, tr), (lead, trail)) in send_idx[start..end].iter().zip(items).zip(&affixes[start..end]) {
            out[*pos] = format!("{lead}{tr}{trail}");
        }
    }
    Ok((out, detected))
}

fn parse_quick(raw: &[u8], tl: &str) -> Result<QuickRes, String> {
    let v: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let mut text = String::new();
    let mut phonetic = String::new();
    if let Some(segs) = v.get(0).and_then(Value::as_array) {
        for seg in segs {
            if let Some(t) = seg.get(0).and_then(Value::as_str) {
                text.push_str(t);
            }
            if phonetic.is_empty() {
                let p = seg
                    .get(3)
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| seg.get(2).and_then(Value::as_str).filter(|s| !s.trim().is_empty()));
                if let Some(p) = p {
                    phonetic = p.trim().to_string();
                }
            }
        }
    }
    if text.trim().is_empty() { return Err("empty translation".into()); }
    let src = v.get(2).and_then(Value::as_str).unwrap_or("").to_string();
    let mut dict = Vec::new();
    if let Some(entries) = v.get(1).and_then(Value::as_array) {
        for entry in entries.iter().take(3) {
            let pos = entry.get(0).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let terms: Vec<String> = entry
                .get(1)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(5)
                .collect();
            if !pos.is_empty() && !terms.is_empty() {
                dict.push(DictEntry { pos, terms });
            }
        }
    }
    Ok(QuickRes { text, src, tl: tl.to_string(), phonetic, dict })
}

fn same_lang(a: &str, b: &str) -> bool {
    let base = |s: &str| s.split('-').next().unwrap_or(s).to_ascii_lowercase();
    !a.is_empty() && base(a) == base(b)
}

fn fetch_quick(text: &str, tl: &str) -> Result<QuickRes, String> {
    let url = format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={tl}&dt=t&dt=bd&dt=rm");
    let body = format!("q={}", form_encode(text));
    let raw = http("POST", &url, "Content-Type: application/x-www-form-urlencoded; charset=utf-8", body.as_bytes())?;
    parse_quick(&raw, tl)
}

pub fn translate_quick(text: &str, target: &str, auto_flip: bool) -> Result<QuickRes, String> {
    let clipped: String = text.trim().chars().take(QUICK_MAX_CHARS).collect();
    if clipped.is_empty() {
        return Err("empty text".into());
    }
    let tl = valid_target(target);
    let res = fetch_quick(&clipped, tl)?;
    if auto_flip && same_lang(&res.src, tl) {
        let alt = if !same_lang(tl, "en") {
            "en"
        } else if same_lang(code(), "en") {
            windows_target() // English text in an English Madify: the Windows region may name another language
        } else {
            valid_target("")
        };
        if alt != tl {
            if let Ok(flipped) = fetch_quick(&clipped, alt) {
                return Ok(flipped);
            }
        }
    }
    Ok(res)
}

#[cfg(test)]
pub fn handle_req(raw: &str) -> Option<String> { handle_req_engine(raw, None) }
pub fn handle_req_engine(raw: &str, ai: Option<crate::ai_translate::Config>) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    if v.get("__madify_tr").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let kind = v.get("kind").and_then(Value::as_str)?;
    let rid = v.get("rid").and_then(Value::as_u64).unwrap_or(0);
    let gen = v.get("gen").and_then(Value::as_u64).unwrap_or(0);
    let tl = v.get("tl").and_then(Value::as_str).unwrap_or("");
    let session = v.get("session").and_then(Value::as_u64).unwrap_or(0);
    let doc = v.get("doc").and_then(Value::as_str).unwrap_or("").chars().take(100).collect::<String>();
    let err = |e: &str| Some(json!({"__madify_tr":true,"kind":kind,"rid":rid,"gen":gen,"doc":doc,"err":e}).to_string());
    if kind == "batch" && session != 0 && ai.is_none() { return err("AI 翻译会话已结束，请重新点击翻译"); }
    // Guard: released automatically when this function ends.
    struct Job;
    impl Drop for Job {
        fn drop(&mut self) {
            RUNNING.fetch_sub(1, Ordering::Relaxed);
        }
    }
    static RUNNING: AtomicUsize = AtomicUsize::new(0);
    let full = RUNNING.fetch_add(1, Ordering::Relaxed) >= JOBS;
    let _job = Job;
    if full {
        return err("busy");
    }
    let reply = match kind {
        "batch" => {
            let texts: Vec<String> = v
                .get("texts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(BATCH_MAX_ITEMS + 1)
                .map(String::from)
                .collect();
            let result = match &ai { Some(cfg) => crate::ai_translate::translate(cfg, &texts), None => translate_batch(&texts, tl) };
            match result {
                Ok((items, src)) => json!({ "__madify_tr": true, "kind": "batch", "rid": rid, "gen": gen, "items": items, "src": src }),
                Err(e) => json!({ "__madify_tr": true, "kind": "batch", "rid": rid, "gen": gen, "err": e }),
            }
        }
        "quick" => {
            let text = v.get("text").and_then(Value::as_str).unwrap_or("");
            let auto_flip = v.get("auto").and_then(Value::as_bool).unwrap_or(true);
            let quick = if let Some(cfg) = ai.as_ref().filter(|c| c.is_local()) {
                let src = crate::ai_translate::local_source_hint(text);
                let target=valid_target(tl);
                let target=if auto_flip && src=="zh-CN" && target=="zh-CN" { "en" } else { target };
                let selected:String=text.trim().chars().take(1200).collect();
                crate::ai_translate::translate_local(cfg,&selected,target).map(|text| QuickRes{
                    text, src:src.into(), tl:target.into(), phonetic:String::new(), dict:Vec::new()
                })
            } else { translate_quick(text, tl, auto_flip) };
            match quick {
                Ok(res) => json!({ "__madify_tr": true, "kind": "quick", "rid": rid, "gen": gen, "res": res }),
                Err(e) => json!({ "__madify_tr": true, "kind": "quick", "rid": rid, "gen": gen, "err": e }),
            }
        }
        _ => return None,
    };
    let mut reply = reply;
    reply["doc"] = json!(doc);
    Some(reply.to_string())
}

pub fn init_js(target: &str, quick: bool, dark: bool) -> String {
    let langs: Vec<Value> = TARGETS.iter().map(|(c, n)| json!({ "c": c, "n": n })).collect();
    let cfg = json!({
        "tl": valid_target(target),
        "quick": quick,
        "dark": dark,
        "langs": langs,
        "fail": tr("Terjemahan gagal"),
        "listen": tr("Dengarkan"),
        "copy": tr("Salin"),
        "close": tr("Tutup"),
    });
    BRIDGE_JS.replace("__MADIFY_TR_CFG__", &cfg.to_string())
}

const BRIDGE_JS: &str = r###"(()=>{
try{
if(window.__madifyTrInit||window.top!==window||!/^https?:$/i.test(location.protocol)||!window.chrome||!window.chrome.webview)return;
window.__madifyTrInit=true;
const CFG=__MADIFY_TR_CFG__;
const LANGS=CFG.langs||[];
const DOC=String(Date.now())+'-'+Math.random().toString(36).slice(2);
const SKIP_TAG=new Set(['SCRIPT','STYLE','NOSCRIPT','TEXTAREA','INPUT','SELECT','OPTION','CODE','PRE','KBD','SAMP','VAR','SVG','MATH','CANVAS','IFRAME','AUDIO','VIDEO']);
const SKIP_ATTR='[data-madify-bilingual],[contenteditable]:not([contenteditable="false"]),[translate="no"],.notranslate,#__madify_tr_host__';
const ST={session:0,batchSize:32,on:false,busy:false,bilingual:false,bilingualCards:new Map(),bilingualCache:new Map(),bilingualRunning:0,bilingualRescan:false,tl:CFG.tl||'en',quick:CFG.quick!==false,dark:!!CFG.dark,gen:0,rid:0,pending:new Map(),cache:new Map(),orig:new WeakMap(),nodes:new Set(),origTitle:null,obs:null,obsTimer:0,inflight:0,lastSel:'',lastRect:null,selTimer:0,quickToken:0,toastTimer:0,btn:null,card:null,toast:null,host:null,shadow:null};
const post=m=>{try{window.chrome.webview.postMessage(m)}catch(e){}};
const sendState=()=>post({__madify_tr:true,kind:'state',on:ST.on,busy:ST.busy,bilingual:ST.bilingual});
const langLabel=c=>{const h=LANGS.find(l=>l.c.toLowerCase()===(c||'').toLowerCase());return h?h.n:(c||'').toUpperCase();};
const shortCode=c=>(c||'').split('-')[0].toUpperCase()||'?';
function ensureUI(){
  if(ST.shadow)return ST.shadow;
  const host=document.createElement('div');
  host.id='__madify_tr_host__';
  host.style.cssText='all:initial;position:fixed;z-index:2147483647;top:0;left:0;width:0;height:0;pointer-events:none;';
  const shadow=host.attachShadow({mode:'closed'});
  // Not a <style> element: sites with a strict CSP block it.
  const style=new CSSStyleSheet();
  style.replaceSync(`
    :host{all:initial;font-family:"Segoe UI",system-ui,-apple-system,sans-serif;}
    .wrap{font-family:"Segoe UI",system-ui,sans-serif;--bg:#1f1e24;--fg:#f4f2f7;--dim:#a8a4b2;--bd:rgba(255,255,255,.14);--hd:#2a2831;--ac:#ff7a2f;--hv:rgba(255,255,255,.1);--sh:0 12px 32px rgba(0,0,0,.48);}
    .wrap.light{--bg:#ffffff;--fg:#1f1d24;--dim:#605c6b;--bd:rgba(20,18,28,.14);--hd:#f3f1f6;--ac:#e02a55;--hv:rgba(20,18,28,.07);--sh:0 10px 28px rgba(20,18,28,.18);}
    .btn{position:fixed;pointer-events:auto;width:30px;height:30px;border-radius:10px;border:1px solid var(--bd);background:var(--bg);color:var(--ac);box-shadow:var(--sh);display:none;align-items:center;justify-content:center;cursor:pointer;padding:0;transition:transform .12s ease;}
    .btn:hover{transform:scale(1.08);background:var(--hd);}
    .card{position:fixed;pointer-events:auto;width:320px;max-width:calc(100vw - 16px);max-height:min(360px,calc(100vh - 16px));border-radius:14px;border:1px solid var(--bd);background:var(--bg);color:var(--fg);box-shadow:var(--sh);display:none;flex-direction:column;overflow:hidden;font-size:13px;line-height:1.45;}
    .head{display:flex;align-items:center;gap:6px;padding:7px 9px;background:var(--hd);border-bottom:1px solid var(--bd);}
    .pair{font-size:11px;font-weight:600;color:var(--dim);white-space:nowrap;letter-spacing:.3px;}
    .sel{margin-left:auto;background:var(--bg);color:var(--fg);border:1px solid var(--bd);border-radius:7px;font-size:11px;padding:2px 5px;outline:none;cursor:pointer;max-width:110px;}
    .ib{width:24px;height:24px;border-radius:7px;border:0;background:transparent;color:var(--dim);display:inline-flex;align-items:center;justify-content:center;cursor:pointer;padding:0;flex:none;}
    .ib:hover{background:var(--hv);color:var(--fg);}
    .body{padding:11px 13px;overflow:auto;user-select:text;}
    .main{font-size:14px;font-weight:500;color:var(--fg);white-space:pre-wrap;word-break:break-word;}
    .ipa{margin-top:4px;font-size:12px;color:var(--ac);font-family:"Segoe UI",sans-serif;}
    .dict{margin-top:9px;padding-top:8px;border-top:1px solid var(--bd);display:flex;flex-direction:column;gap:5px;}
    .pos{font-size:11px;font-weight:700;color:var(--dim);text-transform:lowercase;margin-right:5px;}
    .terms{font-size:12px;color:var(--fg);}
    .err{color:#ff5b6e;font-size:12px;}
    .muted{color:var(--dim);font-size:12px;}
    .toast{position:fixed;pointer-events:auto;top:14px;right:14px;display:none;align-items:center;gap:8px;padding:7px 12px;border-radius:10px;border:1px solid var(--bd);background:var(--bg);color:var(--fg);box-shadow:var(--sh);font-size:12px;}
    .toast.err{color:#ff5b6e;}
  `);
  shadow.adoptedStyleSheets=[style];
  const wrap=document.createElement('div');
  wrap.className=ST.dark?'wrap':'wrap light';
  const btn=document.createElement('button');
  btn.className='btn';
  btn.type='button';
  btn.setAttribute('aria-label','Translate');
  btn.append(TR_ICON());
  const card=document.createElement('div');
  card.className='card';
  const toast=document.createElement('div');
  toast.className='toast';
  wrap.append(btn,card,toast);
  shadow.append(wrap);
  (document.documentElement||document.body).appendChild(host);
  const stop=e=>{e.stopPropagation();};
  btn.addEventListener('mousedown',stop);
  btn.addEventListener('mouseup',stop);
  card.addEventListener('mousedown',stop);
  card.addEventListener('mouseup',stop);
  btn.addEventListener('click',e=>{e.stopPropagation();e.preventDefault();openQuick(ST.lastSel,ST.lastRect,ST.tl,true);});
  ST.host=host;ST.shadow=shadow;ST.wrap=wrap;ST.btn=btn;ST.card=card;ST.toast=toast;
  return shadow;
}
function applyTheme(){if(ST.wrap)ST.wrap.className=ST.dark?'wrap':'wrap light';}
function showToast(msg,isErr,ms){
  ensureUI();
  clearTimeout(ST.toastTimer);
  ST.toast.className=isErr?'toast err':'toast';
  ST.toast.textContent=msg;
  ST.toast.style.display='flex';
  if(ms>0)ST.toastTimer=setTimeout(()=>{ST.toast.style.display='none';},ms);
}
function hideToast(){if(ST.toast)ST.toast.style.display='none';clearTimeout(ST.toastTimer);}
function hideBtn(){if(ST.btn)ST.btn.style.display='none';}
function hideQuick(){ST.quickToken++;hideBtn();if(ST.card)ST.card.style.display='none';}
function clampPos(x,y,w,h){
  const vw=window.innerWidth,vh=window.innerHeight;
  return [Math.max(8,Math.min(x,vw-w-8)),Math.max(8,Math.min(y,vh-h-8))];
}
function request(kind,payload){
  return new Promise((resolve,reject)=>{
    const rid=++ST.rid;
    const timer=setTimeout(()=>{if(ST.pending.delete(rid))reject('timeout');},60000);
    ST.pending.set(rid,{resolve,reject,gen:ST.gen,timer});
    post(Object.assign({__madify_tr:true,kind,rid,gen:ST.gen,doc:DOC,session:kind==='batch'?ST.session:0},payload));
  });
}
function speak(text,lang){
  try{
    if(!window.speechSynthesis||!text)return;
    speechSynthesis.cancel();
    const u=new SpeechSynthesisUtterance(text);
    if(lang)u.lang=lang;
    speechSynthesis.speak(u);
  }catch(e){}
}
function copyText(text,btn){
  const ok=()=>{btn.replaceChildren(OK_ICON());setTimeout(()=>btn.replaceChildren(COPY_ICON()),1100);};
  if(navigator.clipboard&&navigator.clipboard.writeText){
    navigator.clipboard.writeText(text).then(ok).catch(()=>fallbackCopy(text,ok));
  }else{fallbackCopy(text,ok);}
}
function fallbackCopy(text,done){
  try{const ta=document.createElement('textarea');ta.value=text;ta.style.cssText='position:fixed;opacity:0;';document.body.appendChild(ta);ta.select();document.execCommand('copy');ta.remove();done();}catch(e){}
}
const svg=(size,...parts)=>{const N='http://www.w3.org/2000/svg',s=document.createElementNS(N,'svg');
  for(const [k,v] of Object.entries({width:size,height:size,viewBox:'0 0 24 24',fill:'none',stroke:'currentColor','stroke-width':2,'stroke-linecap':'round','stroke-linejoin':'round'}))s.setAttribute(k,v);
  for(const d of parts){const p=document.createElementNS(N,'path');p.setAttribute('d',d);s.appendChild(p);}
  return s;};
const TR_ICON=()=>svg(16,'m5 8 6 6','m4 14 6-6 2-3','M2 5h12','M7 2h1','m22 22-5-10-5 10','M14 18h6');
const SPK_ICON=()=>svg(14,'M11 5 6 9H2v6h4l5 4z','M15.54 8.46a5 5 0 0 1 0 7.07');
const COPY_ICON=()=>svg(14,'M11 9h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2z','M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1');
const OK_ICON=()=>svg(14,'M20 6 9 17l-5-5');
const X_ICON=()=>svg(14,'M18 6 6 18','M6 6l12 12');
const STAR_ICON=()=>svg(14,'M12 2l3 7 7 .6-5.3 4.7 1.7 7-6.4-3.8-6.4 3.8 1.7-7L2 9.6 9 9z');
function englishWord(s){return s.length<=80&&/^[A-Za-z]+(?:[-'][A-Za-z]+)*$/.test(s);}

function placeCard(r){
  const w=Math.min(320,window.innerWidth-16);
  const h=ST.card.offsetHeight||120;
  let x=r?r.left:16;
  let y=r?(r.bottom+8):16;
  if(y+h>window.innerHeight-8&&r&&r.top>h+16)y=r.top-h-8;
  const [cx,cy]=clampPos(x,y,w,Math.min(h,360));
  ST.card.style.left=cx+'px';
  ST.card.style.top=cy+'px';
}
function renderCardHeader(pairText,tl,onSpeak,onCopy,word){
  const head=document.createElement('div');
  head.className='head';
  const pair=document.createElement('span');
  pair.className='pair';
  pair.textContent=pairText;
  const sel=document.createElement('select');
  sel.className='sel';
  for(const l of LANGS){
    const o=document.createElement('option');
    o.value=l.c;o.textContent=l.n;
    if(l.c.toLowerCase()===(tl||'').toLowerCase())o.selected=true;
    sel.appendChild(o);
  }
  sel.addEventListener('change',()=>openQuick(ST.lastSel,ST.lastRect,sel.value,false));
  const spk=document.createElement('button');
  spk.className='ib';spk.type='button';spk.title=CFG.listen;spk.append(SPK_ICON());
  spk.disabled=!onSpeak;
  if(onSpeak)spk.addEventListener('click',onSpeak);
  const cp=document.createElement('button');
  cp.className='ib';cp.type='button';cp.title=CFG.copy;cp.append(COPY_ICON());
  cp.disabled=!onCopy;
  if(onCopy)cp.addEventListener('click',()=>onCopy(cp));
  const cls=document.createElement('button');
  cls.className='ib';cls.type='button';cls.title=CFG.close;cls.append(X_ICON());
  cls.addEventListener('click',hideQuick);
  head.append(pair,sel,spk);
  if(word&&englishWord(word)){
    const star=document.createElement('button');star.className='ib';star.type='button';star.title='收藏到欧路生词本';star.setAttribute('aria-label',star.title);star.append(STAR_ICON());
    star.addEventListener('click',e=>{if(e.isTrusted)post({__madify_tr:true,kind:'wordAction',doc:DOC,action:'favorite',word});});
    head.appendChild(star);
  }
  head.append(cp,cls);
  return head;
}
function openQuick(text,rect,tl,autoFlip){
  if(!text)return;
  ensureUI();
  hideBtn();
  const reqToken=++ST.quickToken;
  ST.card.replaceChildren();
  const body=document.createElement('div');
  body.className='body';
  const m=document.createElement('div');m.className='muted';m.textContent='…';
  body.appendChild(m);
  ST.card.append(renderCardHeader('AUTO → '+shortCode(tl),tl,null,null),body);
  ST.card.style.display='flex';
  placeCard(rect);
  request('quick',{text,tl,auto:!!autoFlip}).then(msg=>{
      if(reqToken!==ST.quickToken||ST.card.style.display==='none')return;
      ST.card.replaceChildren();
      const r=msg.res;
      const b=document.createElement('div');b.className='body';
      const main=document.createElement('div');main.className='main';main.dir='auto';main.textContent=r.text;
      b.appendChild(main);
      if(r.phonetic){
        const ipa=document.createElement('div');ipa.className='ipa';ipa.textContent='/'+r.phonetic+'/';
        b.appendChild(ipa);
      }
      if(r.dict&&r.dict.length){
        const dbox=document.createElement('div');dbox.className='dict';
        for(const e of r.dict){
          const row=document.createElement('div');
          const pos=document.createElement('span');pos.className='pos';pos.textContent=e.pos;
          const terms=document.createElement('span');terms.className='terms';terms.textContent=e.terms.join(', ');
          row.append(pos,terms);
          dbox.appendChild(row);
        }
        b.appendChild(dbox);
      }
      const pair=shortCode(r.src)+' → '+shortCode(r.tl);
      const word=text.trim(),isWord=englishWord(word);
      ST.card.append(renderCardHeader(pair,r.tl,e=>{if(isWord){if(e.isTrusted)post({__madify_tr:true,kind:'wordAction',doc:DOC,action:'speak',word});}else speak(text,r.src);},cp=>copyText(r.text,cp),isWord?word:null),b);
      placeCard(rect);
    }).catch(err=>{
      if(reqToken!==ST.quickToken||ST.card.style.display==='none')return;
      ST.card.replaceChildren();
      const b=document.createElement('div');b.className='body';
      const e=document.createElement('div');e.className='err';e.textContent=String(err).startsWith('本地翻译')?String(err).slice(0,130):CFG.fail+(String(err).match(/^HTTP \d{3}$/)?' ('+err+')':'');
      b.appendChild(e);
      ST.card.append(renderCardHeader('! → '+shortCode(tl),tl,null,null),b);
      placeCard(rect);
  });
}
function isEditable(el){
  if(!el)return false;
  if(el.nodeType===3)el=el.parentElement;
  if(!el||!el.tagName)return false;
  const tag=el.tagName;
  return tag==='INPUT'||tag==='TEXTAREA'||tag==='SELECT'||el.isContentEditable||!!(el.closest&&el.closest('[contenteditable]:not([contenteditable="false"])'));
}
function checkSelection(ev){
  if(!ST.quick)return;
  if(ev&&ST.host&&ev.composedPath&&ev.composedPath().includes(ST.host))return;
  clearTimeout(ST.selTimer);
  ST.selTimer=setTimeout(()=>{
    const sel=window.getSelection&&window.getSelection();
    if(!sel||sel.rangeCount===0||sel.isCollapsed){hideBtn();return;}
    const node=sel.anchorNode||sel.focusNode;
    if(isEditable(node)||isEditable(document.activeElement)){hideBtn();return;}
    const text=(sel.toString()||'').trim();
    if(!text||text.length>1200||!/\p{L}/u.test(text)){hideBtn();return;}
    const r=sel.getRangeAt(0).getBoundingClientRect();
    if(r.width===0&&r.height===0){hideBtn();return;}
    ensureUI();
    ST.lastSel=text;ST.lastRect=r;
    const [bx,by]=clampPos(r.right+4,r.bottom+6,30,30);
    ST.btn.style.left=bx+'px';
    ST.btn.style.top=by+'px';
    ST.btn.style.display='flex';
  },12);
}
function shouldSkipNode(n){
  if(!n||!n.parentElement)return true;
  const p=n.parentElement;
  if(SKIP_TAG.has(p.tagName))return true;
  if(p.closest&&p.closest(SKIP_ATTR))return true;
  const raw=ST.orig.has(n)?ST.orig.get(n):n.nodeValue;
  if(!raw)return true;
  const t=raw.trim();
  if(!t||!/\p{L}/u.test(t))return true;
  return false;
}
function collectNodes(root){
  if(!root)return [];
  const vis=[],rest=[];
  const vh=window.innerHeight||900;
  const walker=document.createTreeWalker(root,NodeFilter.SHOW_TEXT);
  let n;
  while((n=walker.nextNode())){
    if(shouldSkipNode(n))continue;
    const r=n.parentElement.getBoundingClientRect();
    if(r.bottom>=0&&r.top<=vh&&r.width>0&&r.height>0)vis.push(n);else rest.push(n);
  }
  return vis.concat(rest);
}
function stopObserver(){if(ST.obs){ST.obs.disconnect();ST.obs=null;}clearTimeout(ST.obsTimer);}
function startObserver(){
  stopObserver();
  if(!document.body||typeof MutationObserver==='undefined')return;
  const dirty=new Set();
  ST.obs=new MutationObserver(muts=>{
    if(!ST.on)return;
    for(const m of muts){
      if(m.type==='characterData'){
        if(!ST.orig.has(m.target))dirty.add(m.target);
      }else{
        for(const n of m.addedNodes){
          if(n.id==='__madify_tr_host__')continue;
          dirty.add(n);
        }
      }
    }
    if(!dirty.size)return;
    clearTimeout(ST.obsTimer);
    ST.obsTimer=setTimeout(()=>{
      const nodes=[];
      for(const d of dirty){
        if(d.nodeType===3){if(!shouldSkipNode(d))nodes.push(d);}
        else if(d.nodeType===1&&d.isConnected){nodes.push(...collectNodes(d));}
      }
      dirty.clear();
      if(nodes.length&&ST.on)runNodes(nodes,ST.gen,ST.tl,false);
    },350);
  });
  ST.obs.observe(document.body,{childList:true,subtree:true,characterData:false});
}
async function runNodes(nodes,gen,tl,withTitle){
  const byText=new Map();
  if(withTitle){
    if(ST.origTitle===null)ST.origTitle=document.title;
    const tt=ST.origTitle.trim();
    if(tt&&/\p{L}/u.test(tt)){
      const ck=tl+'\0'+tt;
      if(ST.cache.has(ck)){document.title=ST.cache.get(ck);}
      else{byText.set(tt,[{title:true}]);}
    }
  }
  for(const n of nodes){
    if(!n.isConnected)continue;
    if(!ST.orig.has(n))ST.orig.set(n,n.nodeValue);
    ST.nodes.add(n);
    const orig=ST.orig.get(n);
    const ck=tl+'\0'+orig;
    if(ST.cache.has(ck)){n.nodeValue=ST.cache.get(ck);continue;}
    let list=byText.get(orig);
    if(!list){list=[];byText.set(orig,list);}
    list.push(n);
  }
  const unique=Array.from(byText.keys());
  if(!unique.length)return;
  ST.inflight++;
  ST.busy=true;
  sendState();
  showToast('… '+langLabel(tl),false,0);
  try{
    for(let i=0;i<unique.length;i+=ST.batchSize){
      if(gen!==ST.gen||!ST.on)return;
      const slice=unique.slice(i,i+ST.batchSize);
      const msg=await request('batch',{tl,texts:slice});
      if(gen!==ST.gen||!ST.on)return;
      const items=msg.items||[];
      for(let j=0;j<slice.length;j++){
        const orig=slice[j];
        const tr=items[j];
        if(typeof tr!=='string')continue;
        ST.cache.set(tl+'\0'+orig,tr);
        const targets=byText.get(orig)||[];
        for(const t of targets){
          if(t.title){document.title=tr;}
          else if(t.isConnected){t.nodeValue=tr;}
        }
      }
    }
    if(gen===ST.gen&&ST.inflight<=1)hideToast();
  }catch(err){
    if(gen===ST.gen){if(ST.session)stopObserver();showToast(ST.session?'AI 翻译失败：'+String(err).slice(0,120):CFG.fail,true,5000);}
  }finally{
    if(gen===ST.gen)ST.inflight=Math.max(0,ST.inflight-1);
    if(gen===ST.gen&&ST.inflight===0){ST.busy=false;sendState();}
  }
}

// Build one translation per logical visible text block, without replacing any original DOM.
const BI_BLOCK='p,h1,h2,h3,h4,h5,h6,li,dt,dd,figcaption,blockquote,td,th,caption';
const BI_SKIP='script,style,noscript,textarea,input,select,option,button,code,pre,kbd,samp,var,svg,math,canvas,iframe,audio,video,nav,[role="button"],[role="menu"],[role="tab"],[role="menuitem"],[role="listbox"],[hidden],[aria-hidden="true"],'+SKIP_ATTR;
const BI_FLOW=new Set(['block','flow-root','list-item','table-cell']);
// Layout constraints are checked before issuing translation requests. Do not alter
// host styles, force element heights, or add extra flex/grid children.
function biHeight(el,cs,prop){
  try{const v=el.computedStyleMap?.().get(prop);if(v)return String(v);}
  catch(e){}
  return el.style.getPropertyValue(prop)|| (prop==='max-height'?cs.maxHeight:'');
}
function biRisk(el,cs){
  const d=cs.display||'';
  const overflow=cs.overflowY||cs.overflow||'visible';
  const scroll=/^(auto|scroll|overlay)$/.test(overflow);
  const height=biHeight(el,cs,'height'),max=biHeight(el,cs,'max-height');
  const clamp=cs.getPropertyValue('-webkit-line-clamp')||cs.getPropertyValue('line-clamp')||el.style.getPropertyValue('-webkit-line-clamp');
  const fixedHeight=!!height&&!['auto','none','normal','fit-content','max-content','min-content'].includes(height);
  const cap=!!max&&max!=='none'&&max!=='max-content'&&max!=='fit-content';
  const bounded=(!scroll&&(fixedHeight||cap))||(/^(hidden|clip)$/.test(overflow)&&el.clientHeight>0&&el.scrollHeight>el.clientHeight+1);
  return {hidden:d==='none'||cs.visibility==='hidden'||cs.visibility==='collapse'||cs.contentVisibility==='hidden',
    unsafe:bounded||(/^[1-9]\d*$/.test(clamp)||clamp==='auto')||
      /(^|\s)(size|strict|content)(\s|$)/.test(cs.contain||'')||
      (!scroll&&['fixed','absolute','sticky'].includes(cs.position))};
}
function biPlacement(el,source,styles){
  let anchor=el, own=styles(el), after=!BI_FLOW.has(own.display);
  if(el.closest('a')){anchor=el.closest('a');after=true;}
  // If a line-clamped/fixed-height source has its own safe flow parent,
  // put its translation immediately after it; never add height within the clamp.
  for(let a=el;a&&a!==document.body&&a!==document.documentElement;a=a.parentElement){
    const cs=styles(a), risk=biRisk(a,cs);
    if(risk.hidden)return null;
    if(risk.unsafe){
      // Only relocate a single logical block, not an entire multi-item card/toolbar.
      if(a!==el&&a.textContent.replace(/\s+/g,' ').trim()!==source)return null;
      if(['fixed','absolute','sticky'].includes(cs.position))return null;
      anchor=a;after=true;
    }
  }
  if(after&&!biSafeSibling(anchor,styles))return null;
  return {anchor,after};
}
function biSafeSibling(anchor,styles){
  const parent=anchor.parentElement;
  return !!parent&&BI_FLOW.has(styles(parent).display)&&
    !['TD','TH','TR','CAPTION','LI','DT','DD','BODY','HTML'].includes(anchor.tagName);
}
// DOM order alone is insufficient: floating/positioned text, negative margins,
// clamped search snippets and host CSS can put an appended card ABOVE its source.
// Compare actual original text line rects, not the parent (which includes the card).
function biCardFollows(nodes,card){
  if(!card.isConnected)return false;
  const cr=card.getBoundingClientRect();
  if(!cr.width||!cr.height)return false;
  let last=-Infinity;
  try{
    const range=document.createRange();
    if(typeof range.getClientRects!=='function')return true; // DOM-only test environment
    for(const n of nodes){
      if(!n.isConnected||!n.nodeValue?.trim())continue;
      range.selectNodeContents(n);
      for(const r of range.getClientRects())if(r.width>0&&r.height>0)last=Math.max(last,r.bottom);
    }
    range.detach?.();
  }catch(e){return false;}
  return last!==-Infinity&&cr.top>=last-2; // tolerate fractional font/DPI rounding
}
function biInsertCard(placement,item,card){
  const put=(anchor,after)=>after?anchor.after(card):anchor.appendChild(card);
  put(placement.anchor,placement.after);
  if(biCardFollows(item.nodes,card))return true;
  card.remove();
  // A safe normal-flow sibling preserves the logical block and avoids its
  // internal reorder/float/negative-margin rules. Never insert into a flex/grid
  // parent as an extra item, nor move another block's content.
  const styles=e=>getComputedStyle(e);
  if(!placement.after&&biSafeSibling(placement.anchor,styles)){
    put(placement.anchor,true);
    if(biCardFollows(item.nodes,card))return true;
    card.remove();
  }
  // If no layout-safe slot exists, leave the original intact rather than
  // displaying a misleading translation above or over unrelated text.
  return false;
}
function bilingualBlock(n){
  const p=n.parentElement;
  if(!p||p.closest(BI_SKIP)||!n.nodeValue)return null;
  const known=p.closest(BI_BLOCK);
  if(known)return known;
  if(p.closest('a,header,footer,aside'))return null;
  for(let e=p;e&&e!==document.body;e=e.parentElement){
    // Avoid changing layout of flex/grid controls or broad page containers.
    const d=getComputedStyle(e).display;
    if(d==='block'||d==='flow-root'||d==='list-item'||d==='table-cell')return e;
    if(d.includes('flex')||d.includes('grid')||d==='none')return null;
  }
  return null;
}
function bilingualGroups(){
  const groups=new Map();
  if(!document.body)return groups;
  const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);
  let n;
  while((n=walker.nextNode())){
    const el=bilingualBlock(n);
    if(!el)continue;
    let group=groups.get(el);
    if(!group){group=[];groups.set(el,group);}
    group.push(n);
  }
  return groups;
}
function groupText(nodes){
  return nodes.map(n=>n.nodeValue||'').join('').replace(/\s+/g,' ').trim();
}
function splitBilingual(text){
  const chunks=[];let part='',size=0;
  for(const ch of text){
    const add=encodeURIComponent(ch).length;
    if(part&&size+add>(ST.batchSize===1?1800:4200)){chunks.push(part);part='';size=0;}
    part+=ch;size+=add;
  }
  if(part)chunks.push(part);
  return chunks;
}
function storeBilingual(key,value){
  if(ST.bilingualCache.size>=2048&&!ST.bilingualCache.has(key)){
    ST.bilingualCache.delete(ST.bilingualCache.keys().next().value);
  }
  ST.bilingualCache.set(key,value);
}
function removeBilingual(el){
  const old=ST.bilingualCards.get(el);
  if(old){old.card.remove();ST.bilingualCards.delete(el);}
}
function renderBilingual(item,tl,gen){
  if(!ST.on||!ST.bilingual||gen!==ST.gen||!item.el.isConnected)return;
  if(!item.nodes.every(n=>n.isConnected&&item.el.contains(n))||groupText(item.nodes)!==item.source){ST.bilingualRescan=true;return;}
  const tr=item.parts.map(p=>ST.bilingualCache.get(tl+'\0'+p));
  if(tr.some(t=>typeof t!=='string'))return;
  const translated=tr.join('').trim();
  if(!translated||translated===item.source)return;
  removeBilingual(item.el);
  const placement=biPlacement(item.el,item.source,e=>getComputedStyle(e));
  if(!placement)return;
  const card=document.createElement('span');
  card.setAttribute('data-madify-bilingual','');
  card.setAttribute('translate','no');
  card.lang=tl;card.dir='auto';card.textContent=translated;
  // Reset host span rules, transforms, clipping and inherited ellipsis; retain
  // the site's font and text color. Inline important only affects our own node.
  const styles={'all':'initial','display':'block','position':'static','box-sizing':'border-box','width':'auto','min-width':'0','max-width':'100%','height':'auto','max-height':'none','margin':'0.30em 0 0.25em','padding':'0 0 0 0.60em','border-inline-start':'2px solid currentColor','font-family':'inherit','font-size':'0.94em','line-height':'1.6','font-weight':'normal','color':'inherit','opacity':'0.90','white-space':'normal','overflow':'visible','overflow-wrap':'anywhere','word-break':'normal','text-align':'start','text-decoration':'none','text-overflow':'clip','-webkit-line-clamp':'unset','float':'none','clear':'both','transform':'none','writing-mode':'horizontal-tb'};
  for(const [k,v] of Object.entries(styles))card.style.setProperty(k,v,'important');
  if(!biInsertCard(placement,item,card))return;
  ST.bilingualCards.set(item.el,{card,source:item.source,tl});
}
async function runBilingual(gen,tl){
  if(ST.bilingualRunning===gen){ST.bilingualRescan=true;return;}
  ST.bilingualRunning=gen;
  try{
    do{
      ST.bilingualRescan=false;
      if(!ST.on||!ST.bilingual||gen!==ST.gen)return;
      const groups=bilingualGroups();
      for(const [el,old] of ST.bilingualCards){
        if(!el.isConnected||!groups.has(el)||!old.card.isConnected)removeBilingual(el);
      }
      const priority=[],later=[];
      const styleCache=new WeakMap();
      const styles=e=>{let c=styleCache.get(e);if(!c){c=getComputedStyle(e);styleCache.set(e,c);}return c;};
      for(const [el,nodes] of groups){
        if(!el.getClientRects().length||getComputedStyle(el).visibility==='hidden'){removeBilingual(el);continue;}
        const source=groupText(nodes);
        if(!source||!/\p{L}/u.test(source))continue;
        const old=ST.bilingualCards.get(el);
        if(old&&old.source===source&&old.tl===tl&&old.card.isConnected&&biCardFollows(nodes,old.card))continue;
        if(old)removeBilingual(el);
        if(!biPlacement(el,source,styles))continue;
        const rect=el.getBoundingClientRect(),item={el,nodes,source,parts:splitBilingual(source)};
        (rect.bottom>=0&&rect.top<=(window.innerHeight||900)?priority:later).push(item);
      }
      const queue=priority.concat(later);
      // Each wave has a bounded request size; visible paragraphs are translated first.
      let waiting=new Map();
      for(const item of queue){
        if(gen!==ST.gen||!ST.on)return;
        for(const part of item.parts){
          const key=tl+'\0'+part;
          if(ST.bilingualCache.has(key))continue;
          if(!waiting.has(part))waiting.set(part,[]);
          waiting.get(part).push(item);
        }
      }
      for(const item of queue)if(item.parts.every(p=>ST.bilingualCache.has(tl+'\0'+p)))renderBilingual(item,tl,gen);
      const unique=Array.from(waiting.keys());
      if(unique.length){ST.busy=true;sendState();showToast('… '+langLabel(tl),false,0);}
      const step=Math.min(24,ST.batchSize);
      for(let i=0;i<unique.length;i+=step){
        if(gen!==ST.gen||!ST.on)return;
        const slice=unique.slice(i,i+step);
        const msg=await request('batch',{tl,texts:slice});
        if(gen!==ST.gen||!ST.on)return;
        const ready=new Set();
        for(let j=0;j<slice.length;j++){
          if(typeof msg.items?.[j]!=='string')continue;
          storeBilingual(tl+'\0'+slice[j],msg.items[j]);
          for(const item of waiting.get(slice[j])||[])ready.add(item);
        }
        for(const item of ready)if(item.parts.every(p=>ST.bilingualCache.has(tl+'\0'+p)))renderBilingual(item,tl,gen);
      }
      if(gen===ST.gen){ST.busy=false;sendState();hideToast();}
    }while(ST.bilingualRescan);
  }catch(err){
    if(gen===ST.gen){ST.busy=false;sendState();if(ST.session)stopObserver();showToast(ST.session?'AI 翻译失败：'+String(err).slice(0,120):CFG.fail,true,5000);}
  }finally{
    if(ST.bilingualRunning===gen)ST.bilingualRunning=0;
  }
}
function startBilingualObserver(){
  stopObserver();
  if(!document.body)return;
  const generated=n=>{
    const e=n.nodeType===1?n:n.parentElement;
    return !!(e&&(e.id==='__madify_tr_host__'||e.closest('[data-madify-bilingual],#__madify_tr_host__')));
  };
  ST.obs=new MutationObserver(muts=>{
    if(!ST.on||!ST.bilingual)return;
    const relevant=muts.some(m=>{
      if(generated(m.target))return false;
      if(m.type==='characterData'||m.type==='attributes')return true;
      return [...m.addedNodes,...m.removedNodes].some(n=>!generated(n));
    });
    if(!relevant)return;
    clearTimeout(ST.obsTimer);
    ST.obsTimer=setTimeout(()=>{if(ST.on&&ST.bilingual)runBilingual(ST.gen,ST.tl);},500);
  });
  ST.obs.observe(document.body,{childList:true,subtree:true,characterData:true,attributes:true,attributeFilter:['class','style','hidden','aria-hidden']});
}
function translatePage(tl,bilingual,session,batchSize){
  if(ST.on||ST.busy)restorePage();
  if(ST.session!==Number(session||0)){ST.cache.clear();ST.bilingualCache.clear();}
  ST.session=Number(session||0);ST.batchSize=Math.max(1,Math.min(32,Number(batchSize)||32));
  ST.bilingual=!!bilingual;
  if(!document.body)return;
  ST.tl=tl||ST.tl;
  ST.on=true;
  ST.gen++;
  ST.inflight=0;
  sendState();
  if(ST.bilingual){runBilingual(ST.gen,ST.tl);startBilingualObserver();}
  else{const nodes=collectNodes(document.body);runNodes(nodes,ST.gen,ST.tl,true);startObserver();}
}
function restorePage(){
  ST.on=false;
  ST.busy=false;
  ST.bilingual=false;
  ST.bilingualRescan=false;
  ST.gen++;
  ST.inflight=0;
  stopObserver();
  hideToast();
  hideQuick();
  for(const el of ST.bilingualCards.keys())removeBilingual(el);
  for(const n of ST.nodes){
    if(n.isConnected&&ST.orig.has(n))n.nodeValue=ST.orig.get(n);
  }
  ST.nodes.clear();ST.orig=new WeakMap();
  if(ST.origTitle!==null){document.title=ST.origTitle;ST.origTitle=null;}
  for(const [rid,p] of ST.pending){if(p.gen!==ST.gen){clearTimeout(p.timer);ST.pending.delete(rid);p.reject('cancelled');}}
  sendState();
}
window.chrome.webview.addEventListener('message',ev=>{
  const m=ev.data;
  if(!m||!m.__madify_tr)return;
  if(m.cmd==='translate'){translatePage(m.tl,m.bilingual,m.session,m.batchSize);return;}
  if(m.cmd==='restore'){restorePage();return;}
  if(m.cmd==='quick'){
    // The point is in screen pixels.
    const d=window.devicePixelRatio||1,x=m.x/d,y=m.y/d;
    ST.lastSel=m.text;ST.lastRect={left:x,right:x,top:y,bottom:y,width:0,height:0};
    openQuick(m.text,ST.lastRect,ST.tl,true);
    return;
  }
  if(m.cmd==='config'){
    if(m.tl)ST.tl=m.tl;
    if(typeof m.quick==='boolean'){ST.quick=m.quick;if(!ST.quick)hideQuick();}
    if(typeof m.dark==='boolean'){ST.dark=m.dark;applyTheme();}
    return;
  }
  if(m.doc!==DOC)return;
  const p=ST.pending.get(m.rid);
  if(!p)return;
  ST.pending.delete(m.rid);clearTimeout(p.timer);
  if(m.err)p.reject(m.err);else p.resolve(m);
});
window.addEventListener('pageshow',e=>{if(e.persisted)sendState();});
document.addEventListener('mouseup',checkSelection,true);
document.addEventListener('dblclick',checkSelection,true);
document.addEventListener('mousedown',e=>{
  if(ST.host&&e.composedPath&&e.composedPath().includes(ST.host))return;
  hideQuick();
},true);
document.addEventListener('keydown',e=>{if(e.key==='Escape')hideQuick();},true);
}catch(e){}
})()"###;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_and_encoding() {
        assert_eq!(valid_target("vi"), "vi");
        assert_eq!(valid_target("ZH-cn"), "zh-CN");
        assert_eq!(valid_target("ar"), "ar");
        assert_eq!(valid_target("unknown"), valid_target(""));
        assert_eq!(form_encode("a b&é"), "a%20b%26%C3%A9");
    }

    #[test]
    fn native_pdf_detection_and_selection_bounds() {
        for url in ["file:///C:/paper.PDF","https://example.org/doc.pdf?download=1#page=2","chrome-extension://mhjfbmdgcfjbbpaeojofohoefgiehjai/edge_pdf/index.html"] {
            assert!(is_pdf_url(url));
        }
        assert!(!is_pdf_url("https://example.com/html?paper.pdf"));
        let source="One two three four five six";
        let parts=pdf_parts(source,10);
        assert!(parts.iter().all(|p|p.len()<=10));
        assert_eq!(parts.join(" "),source);
        let huge="再结晶".repeat(500);
        let parts=pdf_parts(&huge,1500);
        assert!(parts.iter().all(|p|p.len()<=1500));
        assert_eq!(parts.concat(),huge);
        assert!(translate_pdf_selection("",None).is_err());
        assert!(translate_pdf_selection(&"x".repeat(QUICK_MAX_CHARS+1),None).is_err());
    }

    #[test]
    fn pdf_long_selection_sentence_boundaries_and_cancel(){
        let text="The specimen was annealed at 400.5 C. Grain growth was observed. The oxide particles impeded migration.";
        let parts=pdf_parts(text,65);
        assert!(parts[0].ends_with("observed.") || parts[0].ends_with("C."));
        assert_eq!(parts.join(" "),text);
        let stop=std::sync::atomic::AtomicBool::new(true);
        let mut total=0;
        let long="The grain boundary moved. ".repeat(300);
        let e=translate_pdf_selection_progress(&long,None,Some(&stop),PDF_MAX_CHARS,|done,n,_|{assert_eq!(done,0);total=n;}).unwrap_err();
        assert_eq!(e,"已取消翻译");assert!(total>1);
        assert!(translate_pdf_selection_progress(&"x".repeat(PDF_MAX_CHARS+1),None,None,PDF_MAX_CHARS,|_,_,_|panic!("overflow must not request")).is_err());
    }
    #[test]
    fn chunks_respect_limits() {
        let items: Vec<String> = (0..10).map(|i| format!("item{i}")).collect();
        assert_eq!(chunk_indices(&items, 4, 1000), vec![(0, 4), (4, 8), (8, 10)]);
        let long = vec!["a".repeat(50), "b".repeat(50), "c".repeat(10)];
        assert_eq!(chunk_indices(&long, 32, 60), vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn parses_batch_variants() {
        let nested = br#"[["Xin ch\u00e0o","en"],["Tr\u00ecnh duy\u1ec7t","en"]]"#;
        assert_eq!(parse_batch(nested, 2).unwrap(), (vec!["Xin chào".into(), "Trình duyệt".into()], "en".into()));
        let flat = br#"["Hello","World"]"#;
        assert_eq!(parse_batch(flat, 2).unwrap(), (vec!["Hello".into(), "World".into()], String::new()));
        assert!(parse_batch(flat, 3).is_err());
    }

    #[test]
    fn parses_quick_dictionary_payload() {
        let sample = r#"[[["nhẹ","lightweight",null,null,3],[null,null,null,"ˈlītˌwāt"]],[["adjective",["nhẹ cân","gọn"],[],"light-weight",3]],"en"]"#;
        let res = parse_quick(sample.as_bytes(), "vi").unwrap();
        assert_eq!(res.text, "nhẹ");
        assert_eq!(res.src, "en");
        assert_eq!(res.tl, "vi");
        assert_eq!(res.phonetic, "ˈlītˌwāt");
        assert_eq!(res.dict, vec![DictEntry { pos: "adjective".into(), terms: vec!["nhẹ cân".into(), "gọn".into()] }]);
    }

    #[test]
    fn ignores_unrelated_messages() {
        assert!(handle_req(r#"{"foo":"bar"}"#).is_none());
        assert!(handle_req("not json").is_none());
    }

    #[test]
    fn init_js_embeds_config() {
        let js = init_js("vi", true, false);
        assert!(!js.contains("__MADIFY_TR_CFG__"));
        assert!(js.contains("\"tl\":\"vi\""));
        assert!(js.contains("\"quick\":true"));
        assert!(js.contains("\"dark\":false"));
    }
}

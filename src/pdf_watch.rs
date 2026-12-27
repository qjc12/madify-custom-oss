//! Detect deliberate selection gestures only while the native PDF sidebar is open.
//! No system clipboard access or global input hooks. Scoped native context menu capture.
//! WebView2's native context menu target supplies exact selected text: UIA PDF
//! ranges can have shifted offsets on pages with many text runs.
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc::Sender};
use std::time::{Duration,Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState,VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos,GetForegroundWindow,PostMessageW};

fn dist(a:POINT,b:POINT)->i32{(a.x-b.x).abs().max((a.y-b.y).abs())}
/// Pick a point just inside the release end of a text drag. For a reverse
/// selection, move to the right; for forward selections, move left.
pub fn inside_end(start:POINT,end:POINT,dpi:i32)->POINT{
    let step=(4*dpi/96).max(2);
    let forward=if (end.y-start.y).abs()<=step*2{end.x>=start.x}else{end.y>start.y};
    POINT{x:end.x+if forward{-step}else{step},y:end.y}
}
#[cfg(test)]
#[test]
fn native_probe_inside_drag_both_directions(){
    assert_eq!(inside_end(POINT{x:20,y:30},POINT{x:80,y:30},96).x,76);
    assert_eq!(inside_end(POINT{x:80,y:30},POINT{x:20,y:30},96).x,24);
    assert_eq!(inside_end(POINT{x:80,y:30},POINT{x:20,y:60},96).x,16);
}
pub fn start(hwnd:isize,id:u64,watch:u64,stop:Arc<AtomicBool>,tx:Sender<(u64,String)>){
    // Accessibility is only a change signal, never the text we translate.
    // This also catches very fast drags and keyboard selections.
    let motion=Arc::new(Mutex::new(None));
    start_selection_signal(hwnd,id,watch,stop.clone(),tx.clone(),motion.clone());
    std::thread::spawn(move||unsafe{
        let hwnd=HWND(hwnd as _);
        let mut start:Option<POINT>=None;
        let mut click:Option<(POINT,Instant)>=None;
        let mut moved=false;let mut previous:Option<POINT>=None;
        let send=|m:serde_json::Value|{
            if stop.load(Ordering::Acquire){return false;}
            if tx.send((id,m.to_string())).is_err(){return false;}
            let _=PostMessageW(Some(hwnd),crate::app::WM_TRANSLATE,WPARAM(0),LPARAM(0));
            true
        };
        while !stop.load(Ordering::Acquire) {
            if GetForegroundWindow()!=hwnd {
                start=None;click=None;moved=false;previous=None;
                if let Ok(mut signal)=motion.lock(){*signal=None;}
                std::thread::sleep(Duration::from_millis(150));continue;
            }
            let mut pt=POINT::default();if GetCursorPos(&mut pt).is_err(){continue;}
            if let Some(old)=previous{
                if dist(old,pt)>=4 {if let Ok(mut signal)=motion.lock(){*signal=Some((old,pt,Instant::now()));}previous=Some(pt);}
            }else{previous=Some(pt);}
            let down=GetAsyncKeyState(VK_LBUTTON.0 as i32)<0;
            if down {
                if let Some(first)=start {
                    if !moved && dist(first,pt)>=6 {
                        moved=true;
                        if !send(serde_json::json!({"pdfGestureStart":true,"watch":watch,"x":first.x,"y":first.y})){break;}
                    }
                }else{start=Some(pt);moved=false;}
            }else if let Some(first)=start.take(){
                let drag=moved || dist(first,pt)>=6;
                let double=click.is_some_and(|(p,t)|t.elapsed()<Duration::from_millis(500)&&dist(p,pt)<12);
                if drag || double{
                    if !send(serde_json::json!({"pdfGesture":true,"watch":watch,"sx":first.x,"sy":first.y,"x":pt.x,"y":pt.y,"drag":drag})){break;}
                    click=None;
                }else{click=Some((pt,Instant::now()));}
                moved=false;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });
}

use windows::core::Interface;
use windows::Win32::System::Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CLSCTX_INPROC_SERVER,COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;
unsafe fn selection_signal(ui:&IUIAutomation, hwnd:HWND)->Option<String>{
    let root=ui.ElementFromHandle(hwnd).ok()?;
    let mut el=ui.GetFocusedElement().ok()?;
    let walker=ui.RawViewWalker().ok()?;
    let mut doc=None;
    for _ in 0..36{
        if ui.CompareElements(&el,&root).ok()?.as_bool(){
            let p:IUIAutomationTextPattern=doc?;
            let a=p.GetSelection().ok()?;
            let mut signal=String::new();
            for i in 0..a.Length().ok()?.clamp(0,8){
                let range=a.GetElement(i).ok()?;
                // Bounded hash input: this string is only used to notice that the user
                // changed a PDF selection. It is never sent to a translation provider.
                let s=range.GetText(16001).ok()?.to_string();
                if !s.trim().is_empty(){signal.push_str(&s);}
            }
            return Some(signal);
        }
        if doc.is_none() && el.CurrentControlType().ok()==Some(UIA_DocumentControlTypeId){
            if let Ok(p)=el.GetCurrentPattern(UIA_TextPatternId).and_then(|p|p.cast::<IUIAutomationTextPattern>()){doc=Some(p);}
        }
        el=walker.GetParentElement(&el).ok()?;
    }
    None
}
type PointerMotion=Arc<Mutex<Option<(POINT,POINT,Instant)>>>;
fn start_selection_signal(hwnd:isize,id:u64,watch:u64,stop:Arc<AtomicBool>,tx:Sender<(u64,String)>,motion:PointerMotion){
    std::thread::spawn(move||unsafe{
        if CoInitializeEx(None,COINIT_MULTITHREADED).is_err(){return;}
        struct Com;
        impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize()}}}
        let _com=Com;
        let Ok(ui):Result<IUIAutomation,_>=CoCreateInstance(&CUIAutomation8,None,CLSCTX_INPROC_SERVER) else{return};
        if let Ok(t)=ui.cast::<IUIAutomation2>(){let _=t.SetConnectionTimeout(1800);let _=t.SetTransactionTimeout(2500);}
        let hwnd=HWND(hwnd as _);
        let mut last=String::new();
        while !stop.load(Ordering::Acquire){
            if GetForegroundWindow()==hwnd && GetAsyncKeyState(VK_LBUTTON.0 as i32)>=0 {
                if let Some(s)=selection_signal(&ui,hwnd){
                    if s!=last && GetForegroundWindow()==hwnd && GetAsyncKeyState(VK_LBUTTON.0 as i32)>=0 {
                        last=s;
                        if !last.is_empty(){
                            let mut pt=POINT::default();
                            if GetCursorPos(&mut pt).is_ok()&&!stop.load(Ordering::Acquire){
                                let previous=motion.lock().ok().and_then(|m|*m).filter(|(_,end,t)|t.elapsed()<Duration::from_millis(1000)&&dist(*end,pt)<18).map(|(first,_,_)|first);
                                let first=previous.unwrap_or(pt);
                                let msg=serde_json::json!({"pdfGesture":true,"watch":watch,"sx":pt.x,"sy":pt.y,"x":pt.x,"y":pt.y,"drag":false,"uia":true,"motion":previous.is_some(),"mx":first.x,"my":first.y}).to_string();
                                if tx.send((id,msg)).is_err(){break;}
                                let _=PostMessageW(Some(hwnd),crate::app::WM_TRANSLATE,WPARAM(0),LPARAM(0));
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(280));
        }
    });
}

// Native PDF toolbar is a protected WebView2 surface. Find a real unoccupied
// slot among its accessible controls; never inject into viewer or cover buttons.
// Only query control types/rectangles, and only for an active PDF layout change.
use windows::Win32::Foundation::RECT;
fn toolbar_gap(bar:RECT,controls:&[RECT],dpi:i32)->Option<RECT>{
    let scale=|v:i32|v*dpi.max(96)/96;
    let width=scale(72);let height=scale(28).min(bar.bottom-bar.top-2);
    if height<scale(18){return None;}
    let pad=scale(6);let mut spans:Vec<_>=controls.iter().filter(|r|r.bottom>bar.top&&r.top<bar.bottom&&r.right>bar.left&&r.left<bar.right)
        .map(|r|((r.left-pad).max(bar.left),(r.right+pad).min(bar.right))).collect();
    spans.sort_unstable();let mut cursor=bar.left+pad;let mut best=None;let mut best_w=0;
    for (l,r) in spans.into_iter().chain(std::iter::once((bar.right-pad,bar.right))){
        let len=l-cursor;if len>=width && len>best_w{best=Some(cursor+(len-width)/2);best_w=len;}
        cursor=cursor.max(r);
    }
    let x=best?;let y=bar.top+(bar.bottom-bar.top-height)/2;
    Some(RECT{left:x,top:y,right:x+width,bottom:y+height})
}
#[cfg(test)]
#[test]
fn pdf_toolbar_gap_never_covers_native_controls(){
    let bar=RECT{left:0,top:100,right:800,bottom:144};
    let bounds=[RECT{left:0,top:100,right:270,bottom:144},RECT{left:420,top:100,right:800,bottom:144}];
    let slot=toolbar_gap(bar,&bounds,96).unwrap();assert!(slot.left>270&&slot.right<420);
    assert!(toolbar_gap(bar,&[bar],96).is_none());
}
unsafe fn toolbar_slot(ui:&IUIAutomation,hwnd:HWND,web:RECT,dpi:i32)->Option<RECT>{
    let root=ui.ElementFromHandle(hwnd).ok()?;let walker=ui.ControlViewWalker().ok()?;
    let mut q=std::collections::VecDeque::from([root]);let mut visited=0;
    let to_client=|r:RECT|->RECT{let mut a=POINT{x:r.left,y:r.top};let mut b=POINT{x:r.right,y:r.bottom};let _=windows::Win32::Graphics::Gdi::ScreenToClient(hwnd,&mut a);let _=windows::Win32::Graphics::Gdi::ScreenToClient(hwnd,&mut b);RECT{left:a.x,top:a.y,right:b.x,bottom:b.y}};
    while let Some(el)=q.pop_front(){
        visited+=1;if visited>140{break;}
        if el.CurrentControlType().ok()==Some(UIA_ToolBarControlTypeId){
            let bar=to_client(el.CurrentBoundingRectangle().ok()?);
            if bar.top>=web.top-4&&bar.top<=web.top+30*dpi/96&&bar.bottom<=web.top+80*dpi/96&&bar.left>=web.left-4&&bar.right<=web.right+4{
                let all=el.FindAll(TreeScope_Descendants,&ui.CreateTrueCondition().ok()?).ok()?;
                let mut controls=Vec::new();
                for i in 0..all.Length().ok()?.clamp(0,100){
                    let c=all.GetElement(i).ok()?;let ty=c.CurrentControlType().ok()?;
                    if ty==UIA_GroupControlTypeId||ty==UIA_PaneControlTypeId||ty==UIA_ToolBarControlTypeId||c.CurrentIsOffscreen().ok()?.as_bool(){continue;}
                    let r=to_client(c.CurrentBoundingRectangle().ok()?);if r.right>r.left&&r.bottom>r.top{controls.push(r);}
                }
                if controls.is_empty(){return None;}
                return toolbar_gap(bar,&controls,dpi);
            }
        }
        if let Ok(first)=walker.GetFirstChildElement(&el){
            let mut child=Some(first);for _ in 0..32{
                let Some(c)=child else{break};child=walker.GetNextSiblingElement(&c).ok();q.push_back(c);
                if q.len()>140{break;}
            }
        }
    }
    None
}
pub fn start_toolbar_probe(hwnd:isize,id:u64,seq:u64,web:RECT,dpi:i32,tx:Sender<(u64,String)>){
    std::thread::spawn(move||unsafe{
        if CoInitializeEx(None,COINIT_MULTITHREADED).is_err(){return;}
        struct Com;impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize()}}}let _com=Com;
        let Ok(ui):Result<IUIAutomation,_>=CoCreateInstance(&CUIAutomation8,None,CLSCTX_INPROC_SERVER) else{return};
        if let Ok(t)=ui.cast::<IUIAutomation2>(){let _=t.SetConnectionTimeout(800);let _=t.SetTransactionTimeout(1200);}
        let hwnd=HWND(hwnd as _);let mut slot=None;
        for _ in 0..3{slot=toolbar_slot(&ui,hwnd,web,dpi);if slot.is_some(){break;}std::thread::sleep(Duration::from_millis(300));}
        let bounds=slot.map(|r|[r.left,r.top,r.right,r.bottom]);
        let msg=serde_json::json!({"pdfToolbarProbe":true,"seq":seq,"bounds":bounds}).to_string();
        let _=tx.send((id,msg));let _=PostMessageW(Some(hwnd),crate::app::WM_TRANSLATE,WPARAM(0),LPARAM(0));
    });
}

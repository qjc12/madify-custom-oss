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

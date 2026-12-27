//! Read the focused PDF document's accessibility selection only while its native
//! split panel is open. No clipboard, global hooks, or webpage script injection.
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::Sender};
use std::time::Duration;
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CLSCTX_INPROC_SERVER,COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState,VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow,PostMessageW};

unsafe fn selection(automation:&IUIAutomation, hwnd:HWND)->Option<String>{
    let root=automation.ElementFromHandle(hwnd).ok()?;
    let mut el=automation.GetFocusedElement().ok()?;
    let walker=automation.RawViewWalker().ok()?;
    let mut doc=None;
    for _ in 0..36 {
        if automation.CompareElements(&el,&root).ok()?.as_bool() {
            let p=doc?;
            return read_ranges(&p);
        }
        if doc.is_none() && el.CurrentControlType().ok()==Some(UIA_DocumentControlTypeId) {
            if let Ok(p)=el.GetCurrentPattern(UIA_TextPatternId).and_then(|p|p.cast::<IUIAutomationTextPattern>()) {
                doc=Some(p);
            }
        }
        el=walker.GetParentElement(&el).ok()?;
    }
    None
}
unsafe fn read_ranges(p:&IUIAutomationTextPattern)->Option<String>{
    let arr=p.GetSelection().ok()?;
    let n=arr.Length().ok()?.clamp(0,4);
    let mut text=String::new();
    for i in 0..n {
        let range=arr.GetElement(i).ok()?;
        let s=range.GetText((crate::translate::QUICK_MAX_CHARS+1) as i32).ok()?.to_string();
        if !s.trim().is_empty() {
            if !text.is_empty(){text.push('\n');}
            text.push_str(&s);
        }
    }
    let text=text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}
pub fn start(hwnd:isize,id:u64,watch:u64,stop:Arc<AtomicBool>,tx:Sender<(u64,String)>){
    std::thread::spawn(move||unsafe{
        if CoInitializeEx(None,COINIT_MULTITHREADED).is_err(){return;}
        struct Com;
        impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize()}}}
        let _com=Com;
        let Ok(ui):Result<IUIAutomation,_>=CoCreateInstance(&CUIAutomation8,None,CLSCTX_INPROC_SERVER) else{return};
        if let Ok(t)=ui.cast::<IUIAutomation2>() {
            let _=t.SetConnectionTimeout(1800);let _=t.SetTransactionTimeout(1800);
        }
        let hwnd=HWND(hwnd as _);
        let mut last=String::new();
        while !stop.load(Ordering::Acquire) {
            // Scope to this window. Wait until the selection drag is released.
            if GetForegroundWindow()==hwnd && GetAsyncKeyState(VK_LBUTTON.0 as i32)>=0 {
                if let Some(s)=selection(&ui,hwnd) {
                    if s!=last && !stop.load(Ordering::Acquire) {
                        last=s.clone();
                        let m=serde_json::json!({"pdfSelection":true,"watch":watch,"text":s}).to_string();
                        if tx.send((id,m)).is_err(){break;}
                        let _=PostMessageW(Some(hwnd),crate::app::WM_TRANSLATE,WPARAM(0),LPARAM(0));
                    }
                }else{last.clear();}
            }
            std::thread::sleep(Duration::from_millis(280));
        }
    });
}

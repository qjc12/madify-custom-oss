//! One-shot native pronunciation and Eudic helper; no tokens in the browser or command line.
use std::os::windows::process::CommandExt;
pub fn valid_word(s:&str)->bool{
    let s=s.trim().as_bytes();(!s.is_empty()&&s.len()<=80&&s[0].is_ascii_alphabetic()&&s[s.len()-1].is_ascii_alphabetic())&&
    s.iter().enumerate().all(|(i,b)|b.is_ascii_alphabetic()||((*b==b'-'||*b==b'\'')&&i>0&&i+1<s.len()&&s[i-1].is_ascii_alphabetic()&&s[i+1].is_ascii_alphabetic()))
}
pub fn launch(action:&str,word:&str)->Result<(),String>{
    if !["--speak","--favorite","--favorite-confirm","--configure"].contains(&action){return Err("无效的查词操作".into());}
    if action!="--configure"&&!valid_word(word){return Err("请选择一个英文单词".into());}
    let exe=std::env::current_exe().map_err(|_|"无法定位浏览器")?;
    let tool=exe.parent().ok_or("无法定位查词组件")?.join("WordTools.exe");
    if !tool.is_file(){return Err("缺少 WordTools.exe，请使用完整定制版安装包".into());}
    let mut cmd=std::process::Command::new(tool);cmd.arg(action);if action!="--configure"{cmd.arg(word.trim());}
    cmd.creation_flags(0x08000000).spawn().map(|_|()).map_err(|_|"无法启动查词组件".into())
}
#[test]
fn valid_english_word_only(){
    for w in ["hello","recrystallization","high-temperature","don't"]{assert!(valid_word(w));}
    for w in ["","-word","a--b","two words","https://example.org","\r\n","铼","C:\\a"]{assert!(!valid_word(w));}
}

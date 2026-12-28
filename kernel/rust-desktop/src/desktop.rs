use alloc::{format,string::{String,ToString},vec,vec::Vec};
use core::sync::atomic::Ordering;
use crate::{editor::{Action,Editor},console,keyboard,minifs::{self,Item,Change},mq,pages,sched,task,terminal::{self,Terminal},trap,graphics,screen::*};
use oslab_virtio_input::EventRecord;

const NAMES:[&str;6]=["文件管理器","终端","资源监视器","桌面背景","文本编辑器","移动方块"];
const THEMES:[&str;3]=["暮色湖畔","青绿山谷","紫罗兰"];
const DOCK:i32=378;
const ROW:i32=33;
const VISIBLE:usize=8;
#[derive(Clone,Copy)]
struct Window { x:i32,y:i32,w:i32,h:i32 }
impl Window {
    fn hit(&self,x:i32,y:i32)->bool{ inside(x,y,self.x,self.y,self.w,self.h) }
}
pub(crate) fn inside(x:i32,y:i32,a:i32,b:i32,w:i32,h:i32)->bool{ x>=a && x<a+w && y>=b && y<b+h }
fn dock(x:i32,y:i32)->Option<usize>{
    if !inside(x,y,DOCK,642,396,64) || (x-DOCK)%66>=60 {return None;}
    Some(((x-DOCK)/66) as usize)
}
fn size(n:usize)->String{
    if n<1024 {format!("{} B",n)}
    else if n<1048576 {format!("{} KB",n.div_ceil(1024))}
    else {format!("{}.{} MB",n/1048576,n%1048576*10/1048576)}
}

#[derive(Clone,Copy,PartialEq,Debug)]
enum Edit { Browse, New, Rename, Write, Delete }
struct Desk {
    windows:[Window;5],
    order:Vec<usize>,
    minimized:[bool;5],
    mouse:(i32,i32),
    down:bool,
    power:bool,
    drag:Option<(usize,i32,i32)>,
    wall:usize,
    files:Vec<Item>,
    sel:usize,
    first:usize,
    edit:Edit,
    field:String,
    notice:String,
    tty:Terminal,
    cmd:String,
    history:Vec<String>,
    recall:usize,
    shift:bool,
    ctrl:bool,
    editor:Editor,
    closing:bool,
    fault:bool,
    fallback:bool,
    flash_until:u64,
    start:u64,
    samples:[u32;40],
    last:u64,
    saved:u64,
    original:Option<(String,String)>,
}
impl Desk {
    fn new()->Self{
        let start=trap::time();
        Self {
            windows:[Window{x:54,y:102,w:552,h:410},Window{x:288,y:184,w:620,h:376},
                Window{x:748,y:313,w:352,h:271},Window{x:324,y:212,w:504,h:216},
                Window{x:216,y:84,w:720,h:502}],
            order:vec![2,0],minimized:[false;5],mouse:(642,514),down:false,power:false,drag:None,wall:0,
            files:minifs::list(),sel:0,first:0,edit:Edit::Browse,field:String::new(),notice:String::new(),
            tty:Terminal::start(),cmd:String::new(),history:Vec::new(),recall:0,shift:false,ctrl:false,editor:Editor::default(),closing:false,fault:false,fallback:false,flash_until:0,
            start,samples:[0;40],last:0,saved:0,original:None,
        }
    }
    fn focus(&mut self,id:usize){
        self.order.retain(|&a| a!=id);
        self.order.push(id);  // 先移除再加入，窗口回到前面，按键交给这个窗口
        self.minimized[id]=false;
        let _=console::write_line(format_args!("[Luma] focus {}",id));
    }
    fn block(&mut self)->bool{
        if !self.editor.modified(){return false;}
        self.focus(4);
        self.editor.warn();
        true
    }
    fn activate_editor(&mut self){
        if !self.editor.name.is_empty(){self.focus(4);}
        else if self.files.get(self.sel).is_none_or(|f|f.binary){
            self.focus(0);
            self.begin(Edit::New);
        } else {self.open();}
    }
    fn open(&mut self){
        let Some(file)=self.files.get(self.sel) else {return;};
        if file.binary {self.focus(0); self.notice="系统文件只读".into();return;}
        if file.name!=self.editor.name && self.block(){return;}  // 打开另一个文件前，先确认当前内容已经保存
        if !self.editor.modified(){self.editor=Editor::open(&self.files[self.sel]);}
        self.focus(4);
    }
    fn editor_action(&mut self,action:Action){
        match action {
            Action::Close=>{self.editor=Editor::default(); self.hide(4,false);}
            Action::Saved=>{
                self.refresh(&self.editor.name.clone());
                self.notice="已更新文件".into();
            }
            Action::Nothing=>{}
        }
    }
    fn hide(&mut self,id:usize,mini:bool){
        if id==4 && !mini {
            if self.block(){return;}
            self.editor=Editor::default();
        }
        self.order.retain(|&a| a!=id);  // 只从画面上移除窗口，终端任务仍可继续运行
        self.minimized[id]=mini;
        if id==0 && !mini {self.edit=Edit::Browse;}
        let _=console::write_line(format_args!("[Luma] hidden {} minimized={}",id,mini));
    }
    fn refresh(&mut self,select:&str){
        self.files=minifs::list();  // 重读文件目录，显示终端对文件的修改
        self.sel=self.files.iter().position(|f| f.name==select).unwrap_or(0);
        self.reveal();
    }
    fn reveal(&mut self){
        self.first=self.first.min(self.sel).max((self.sel+1).saturating_sub(VISIBLE)).min(self.files.len().saturating_sub(VISIBLE));
    }
    fn begin(&mut self,edit:Edit){
        if edit==Edit::Write {self.open(); return;}
        if self.block(){return;}
        let item=self.files.get(self.sel);
        if edit!=Edit::New && item.is_none_or(|e| e.binary) {
            self.notice="系统文件只读".into();
            return;
        }
        self.notice.clear();
        self.original=item.map(|f| (f.name.clone(),f.text.clone()));
        self.field=match edit {
            Edit::Rename|Edit::Delete=>item.unwrap().name.clone(),
            _=>String::new(),
        };
        self.edit=edit;
    }
    fn commit(&mut self){
        if self.block(){return;}
        let name=self.files.get(self.sel).map_or("",|f| f.name.as_str());
        if self.edit!=Edit::New && self.original.as_ref().is_none_or(|(old,body)| {
            old!=name || minifs::list().iter().all(|f| f.name!=*old || f.binary || f.text!=*body)
        }){
            self.notice="文件已更改，请取消后重试".into();
            return;
        }
        let (target,op)=match self.edit {
            Edit::New=>(self.field.as_str(),Change::New),
            Edit::Rename=>(name,Change::Rename(&self.field)),  // 改名时把旧名和新名一起交给 MiniFS
            Edit::Delete=>(name,Change::Remove),
            _=>return,
        };
        match minifs::change(target,op) {
            Ok(())=>{
                let choice=if self.edit==Edit::Rename {self.field.clone()} else {target.to_string()};
                let _=console::write_line(format_args!("[Luma] file {:?} {} -> {}",self.edit,target,choice));
                let new=self.edit==Edit::New;
                if self.editor.name==target {self.hide(4,false);}
                self.refresh(&choice);
                self.edit=Edit::Browse;
                self.notice="操作成功".into();
                if new {self.open();}
            }
            Err(e)=>self.notice=match e {-17=>"名称已存在",-22=>"文件名无效",-28=>"空间不足",-27=>"内容过长",_=>"文件已更改"}.into(),
        }
    }
    fn press(&mut self,x:i32,y:i32){
        if inside(x,y,1096,0,56,38){return;}
        if let Some(id)=dock(x,y) {
            if id==4 && self.editor.name.is_empty(){
                self.activate_editor();
            } else if id==5 {
                if self.tty.owner==self.tty.id && self.cmd.is_empty(){terminal::send(b"play move\n");}  // 点图标和在终端输入 play move 使用同一个 shell
                else {self.notice="请先完成终端操作".into();}
                self.focus(1);
            } else if self.order.last()==Some(&id){self.hide(id,true);} else {self.focus(id);}
            return;
        }
        let Some(id)=self.order.iter().rev().find(|&&i| self.windows[i].hit(x,y)).copied() else {return;};  // 从前向后找第一个点中的窗口，避免点到后面的窗口
        self.focus(id);
        let win=self.windows[id];
        let (u,v)=(x-win.x,y-win.y);
        if v<44 {
            if u>=win.w-39 {self.hide(id,false);}
            else if u>=win.w-74 {self.hide(id,true);}
            else {self.drag=Some((id,u,v));}  // 记下按下时在窗口内的 X、Y，移动窗口时继续使用
            return;
        }
        if id==4 {
            let action=self.editor.click(u,v);
            self.editor_action(action);
            return;
        }
        if id==3 && (68..=190).contains(&v) && (20..485).contains(&u){
            self.wall=((u-20)/155) as usize;
            let _=console::write_line(format_args!("[Luma] wallpaper {}",self.wall));
        }
        if id!=0 {return;}
        if self.edit!=Edit::Browse {
            if inside(u,v,433,260,80,34){self.commit();}
            else if inside(u,v,344,260,80,34){self.edit=Edit::Browse;self.notice.clear();}
            return;
        }
        if inside(u,v,14,99,281,ROW*VISIBLE as i32) {
            let i=self.first+((v-99)/ROW) as usize;
            if i<self.files.len(){self.sel=i;self.notice.clear();}
        }
        for (i,action) in [Edit::New,Edit::Write,Edit::Rename,Edit::Delete].into_iter().enumerate(){
            if inside(u,v,16+i as i32*85,51,78,32){self.begin(action);}
        }
        if inside(u,v,470,51,64,32){self.refresh("");self.notice.clear();}
    }
    fn pointer(&mut self,x:i32,y:i32,down:bool,wheel:i32){
        if self.closing {return;}
        self.mouse=(x,y);
        let over_power=inside(x,y,1096,0,56,38);
        if down && !self.down {self.power=over_power; self.press(x,y);}
        if !down && self.down && self.power && over_power {self.shutdown();}  // 只在关机图标内按下和松开时执行关机
        if let Some((id,dx,dy))=self.drag {
            let w=&mut self.windows[id];
            w.x=(x-dx).clamp(0,W-w.w);
            w.y=(y-dy).clamp(40,625-w.h);
            if !down {
                let _=console::write_line(format_args!("[Luma] moved {} {} {}",id,w.x,w.y));
                self.drag=None;
            }
        }
        self.down=down;
        if wheel!=0 {
            match self.order.last() {
                Some(4)=>self.editor.scroll(wheel),
                Some(0)=>self.first=(self.first as i32-wheel).clamp(0,self.files.len().saturating_sub(VISIBLE) as i32) as usize,
                Some(1)=>self.tty.offset=(self.tty.offset as i32+wheel*2).clamp(0,self.tty.lines.len().saturating_sub(1) as i32) as usize,
                _=>{}
            }
        }
    }
    fn shutdown(&mut self){
        if self.fault || self.block(){return;}  // 磁盘有错误或编辑内容未保存时先不关机
        if self.tty.owner==self.tty.id && !self.closing {
            self.closing=true;
            terminal::send(b"exit\n");  // 先请 shell 退出，再回到内核检查关机状态
        } else if !self.closing {self.focus(1);}
    }
    fn key(&mut self,e:EventRecord){
        if self.closing {return;}
        if e.event_type==u16::MAX {self.shift=false;self.ctrl=false;}
        if e.event_type!=1 {return;}
        let k=e.code;
        if k==29 || k==97 {self.ctrl=e.value!=0;return;}
        if k==42 || k==54 {self.shift=e.value!=0;return;}
        if e.value==0 {return;}
        let b=ascii(k,self.shift);
        if (59..=62).contains(&k){self.focus((k-59) as usize);return;}
        if k==63 {self.activate_editor(); return;}
        if k==88 {self.shutdown();return;}
        if k==15 && self.order.len()>1 {self.order.rotate_left(1);return;}
        let Some(&id)=self.order.last() else {return;};  // 把按键交给当前在前面的窗口
        if id==4 {
            if k==1 && !self.editor.modal(){self.hide(4,true);return;}
            let action=self.editor.key(k,b,self.ctrl);
            self.editor_action(action);
            return;
        }
        if k==1 && !(id==0 && self.edit!=Edit::Browse) && !(id==1 && self.tty.owner!=self.tty.id) {self.hide(id,true);return;}
        if id==0 {
            if self.edit==Edit::Browse {
                match k {
                    103=>self.sel=self.sel.saturating_sub(1),
                    108=>self.sel=(self.sel+1).min(self.files.len().saturating_sub(1)),
                    49=>self.begin(Edit::New),
                    19=>self.begin(Edit::Rename),
                    28=>self.begin(Edit::Write),
                    111=>self.begin(Edit::Delete),
                    _=>{}
                }
                self.reveal();
            } else {
                match k {
                    1=>{self.edit=Edit::Browse;self.notice.clear();}
                    28=>self.commit(),
                    14 if self.edit!=Edit::Delete=>{self.field.pop();}
                    _ if b>=32 && self.edit!=Edit::Delete && self.field.len()<48=>{
                        self.field.push(b as char);
                    }
                    _=>{}
                }
            }
        } else if id==1 {
            if self.tty.owner!=self.tty.id {  // 子任务在运行时把按键交给子任务，不加入 shell 命令行
                match k {
                    1=>terminal::send(&[27]),28=>terminal::send(b"\r"),14=>terminal::send(&[8]),
                    103=>terminal::send(b"\x1b[A"),108=>terminal::send(b"\x1b[B"),
                    105=>terminal::send(b"\x1b[D"),106=>terminal::send(b"\x1b[C"),
                    _ if b>=32=>terminal::send(&[b]),_=>{}
                }
                return;
            }
            self.tty.offset=0;
            match k {
                28=>{
                    if self.cmd.trim()=="exit" && (self.fault || self.block()){return;}
                    terminal::send(self.cmd.as_bytes());  // 按 Enter 提交整行命令，后面再加一个 LF
                    terminal::send(b"\n");
                    if !self.cmd.is_empty(){
                        if self.history.len()>=48 {self.history.remove(0);}
                        self.history.push(core::mem::take(&mut self.cmd));
                    }
                    self.recall=self.history.len();
                }
                14=>{self.cmd.pop();}
                103|108=>{
                    self.recall=if k==103 {self.recall.saturating_sub(1)} else {(self.recall+1).min(self.history.len())};
                    self.cmd=self.history.get(self.recall).cloned().unwrap_or_default();
                }
                _ if b>=32 && self.cmd.len()<255=>self.cmd.push(b as char),
                _=>{}
            }
        } else if id==3 && (2..=4).contains(&k){self.wall=(k-2) as usize;}
    }
}

fn ascii(k:u16,shift:bool)->u8{
    let plain=b"  1234567890-=  qwertyuiop[]  asdfghjkl;'\x60 \\zxcvbnm,./";
    let upper=b"  !@#$%^&*()_+  QWERTYUIOP{}  ASDFGHJKL:\"~ |ZXCVBNM<>?";
    if k==57 {return 32;}
    if !matches!(k,2..=13|16..=27|30..=41|43..=53) {return 0;}
    if shift {upper[k as usize]} else {plain[k as usize]}
}

pub(crate) fn button(c:&mut Canvas,x:i32,y:i32,w:i32,name:&str,bg:u32,fg:u32){
    c.round(x,y,w,32,8,bg);
    c.label(x+(w-name.chars().count() as i32*14)/2,y+21,fg,name);
}
impl Desk {
    fn files_view(&self,c:&mut Canvas,x:i32,y:i32){
        for (i,t) in ["新建","编辑","重命名","删除"].iter().enumerate(){
            let hot=inside(self.mouse.0,self.mouse.1,x+16+i as i32*85,y+51,78,32);
            let (a,b)=match (i,hot) {(0,_)|(_,true)=>(BLUE,WHITE),(3,_)=>(0xffe8e8,0xb8384c),_=>(0xe6edfb,0x32507c)};
            button(c,x+16+i as i32*85,y+51,78,t,a,b);
        }
        button(c,x+470,y+51,64,"刷新",0xe6edfb,0x32507c);
        c.round(x+306,y+99,228,263,11,0xe9eef9);
        for (j,it) in self.files.iter().skip(self.first).take(VISIBLE).enumerate(){
            let v=y+99+ROW*j as i32;
            let focus=self.sel==j+self.first;
            if focus {c.round(x+14,v,276,31,7,0xd7e6ff);}
            let (a,b)=if it.binary {(0xe6defc,0x8058cf)} else {(0xbdebf1,0x138ea3)};
            c.round(x+23,v+7,15,18,3,a);
            c.rect(x+26,v+13,9,2,b);
            c.rect(x+26,v+17,6,2,b);
            c.text(x+48,v+21,0,if focus {BLUE} else {INK},&it.name,158);
            c.label(x+214,v+21,MUTED,&size(it.size));
        }
        let n=self.files.len();
        if n>VISIBLE {
            let h=260*VISIBLE as i32/n as i32;
            c.round(x+294,y+100+(260-h)*self.first as i32/(n-VISIBLE) as i32,4,h,2,0x9daecc);
        }
        if let Some(it)=self.files.get(self.sel){
            c.text(x+322,y+128,1,INK,&it.name,198);
            c.label(x+322,y+154,MUTED,&format!("{}   ·   {}",if it.binary {"二进制文件"} else {"文本文件"},size(it.size)));
            c.rect(x+322,y+170,196,1,0xcbd6ea);
            if it.binary {c.label(x+322,y+199,MUTED,"仅显示文件信息");}
            else {
                let (mut u,mut v)=(x+322,y+198);
                for ch in it.text.chars(){
                    if ch=='\r' {continue;}
                    if ch=='\n' || u+(if ch.is_ascii(){9}else{18})>x+518 {
                        v+=20;
                        u=x+322;
                        if v>y+338 {break;}
                        if ch=='\n' {continue;}
                    }
                    u=c.text(u,v,2,INK,ch.encode_utf8(&mut [0;4]),20);
                }
                if it.text.is_empty() {c.label(x+322,y+199,MUTED,"空文件");}
            }
        }
        c.label(x+20,y+391,MUTED,&format!("MiniFS    /    {} 个文件",n));
        c.label(x+315,y+391,BLUE,&self.notice);
        if self.edit!=Edit::Browse {
            c.panel(x+1,y+44,550,363,12,0x142441,103);
            c.round(x+25,y+110,502,201,14,WHITE);
            let title=match self.edit {Edit::New=>"新建文件",Edit::Rename=>"重命名文件",_=>"确定删除这个文件？"};
            c.text(x+45,y+142,1,INK,title,400);
            c.round(x+45,y+157,462,48,7,0xe8eefb);
            let chars=self.field.chars().count();
            let s:String=self.field.chars().skip(chars.saturating_sub(46)).map(|ch| if ch=='\n' {'↵'} else {ch}).collect();
            let end=c.text(x+58,y+187,2,INK,&s,437);
            if self.edit!=Edit::Delete {c.rect(end+1,y+171,2,20,BLUE);}
            c.label(x+46,y+230,MUTED,if self.notice.is_empty() {"Enter  确认     Esc  取消"} else {&self.notice});
            button(c,x+344,y+260,80,"取消",BG,MUTED);
            button(c,x+433,y+260,80,"确认",if self.edit==Edit::Delete {0xc83e51} else {BLUE},WHITE);
        }
    }
    fn monitor(&self,c:&mut Canvas,x:i32,y:i32){
        let free=pages::free_count();
        let used=pages::COUNT-free;  // 已用页数 = 物理页数 - 可用页数
        c.label(x+20,y+70,MUTED,"物理页使用量");
        c.text(x+20,y+102,3,INK,&format!("{} / {}",used,pages::COUNT),237);
        c.text(x+266,y+101,1,BLUE,&format!("{}.{}%",used*100/pages::COUNT,used*1000/pages::COUNT%10),75);
        c.round(x+20,y+115,312,7,3,0xdce6f5);
        c.round(x+20,y+115,(used*312/pages::COUNT) as i32,7,3,BLUE);
        c.label(x+20,y+150,MUTED,"调度次数 / 秒");
        c.text(x+261,y+150,2,BLUE,&format!("{}",self.samples[39]),74);
        let peak=(*self.samples.iter().max().unwrap()).max(4);
        for (i,&n) in self.samples.iter().enumerate(){
            let h=(n*43/peak) as i32+3;
            c.round(x+20+i as i32*8,y+208-h,5,h,2,if h>3 {0x00a297} else {0xb5c9de});
        }
        c.rect(x+18,y+223,316,1,0xdee5f1);
        c.label(x+20,y+251,INK,&format!("任务  {} / 8",task::count()));
        c.label(x+122,y+251,INK,&format!("队列  {} / 16",mq::count()));
        c.label(x+237,y+251,INK,&format!("时钟  {}",sched::ticks()));
    }
    fn terminal_view(&self,c:&mut Canvas,x:i32,y:i32){
        c.round(x+7,y+44,606,325,10,0x101b33);
        let mut lines=Vec::new();
        let end=self.tty.lines.len().saturating_sub(self.tty.offset);
        for (i,line) in self.tty.lines.iter().take(end).enumerate().rev(){
            let mut s=String::from_utf8_lossy(line).into_owned();
            if i+1==self.tty.lines.len() && self.tty.owner==self.tty.id {s.push_str(&self.cmd);}  // 命令尚未提交时只在当前行显示
            let mut part=String::new();
            let mut width=0;
            let mut pieces=Vec::new();
            for ch in s.chars(){
                let w=if ch.is_ascii(){1}else{2};
                if width+w>63 {pieces.push(core::mem::take(&mut part)); width=0;}
                part.push(ch);
                width+=w;
            }
            pieces.push(part);
            lines.extend(pieces.into_iter().rev());
            if lines.len()>=14 {break;}
        }
        lines.truncate(14);
        for (i,t) in lines.iter().rev().enumerate() {
            let v=y+69+i as i32*19;
            let end=c.text(x+22,v,2,if t.starts_with("oslab>") {0x6fefcf} else {0xe4edff},t,575);
            if i+1==lines.len() && self.tty.offset==0 && self.order.last()==Some(&1) {c.rect(end+2,v-13,7,16,0x82ebdb);}
        }
        c.rect(x+21,y+331,570,1,0x263a59);
        c.text(x+21,y+355,2,0x8b9fbf,&format!("MiniFS  /   PID {}     UP/DOWN  history     F12  power",self.tty.owner),570);
    }
    fn paint(&self,c:&mut Canvas){
        c.wallpaper(self.wall);
        c.panel(0,0,W,38,0,0x0c1b39,172);
        c.logo(19,10,1);
        c.text(49,25,1,WHITE,"Luma",96);
        c.rect(110,11,1,16,0x839fc6);
        c.text(131,25,0,WHITE,self.order.last().map_or("桌面",|&i|NAMES[i]),175);
        if self.fault {c.label(415,25,0xffb5b5,"磁盘写入失败，正在重试，请勿关机");}
        else if trap::time()<self.flash_until {c.dot(620,19,4,0x77e4cf); c.label(633,25,0xa7ffeb,"游戏存档已同步到磁盘");}
        else if self.editor.modified() {c.dot(705,19,4,0xffc85d); c.label(718,25,0xffe9ac,"文本尚未保存");}
        else if self.fallback {c.label(415,25,0xffe9ac,"已恢复上一份有效存档");}
        else {c.dot(748,19,4,0x77e4cf); c.label(761,25,0xd6e8ff,"磁盘已同步");}
        let up=(trap::time()-self.start)/10000000;
        c.text(883,25,0,0xd6e8ff,"RV64    ·    运行时间",170);
        c.text(1016,25,2,WHITE,&format!("{:02}:{:02}:{:02}",up/3600,up/60%60,up%60),83);
        c.dot(1120,19,8,WHITE);
        c.dot(1120,19,6,0x23395f);
        c.rect(1117,9,7,7,0x23395f);
        c.rect(1119,9,2,10,WHITE);
        for &i in &self.order {  // 从后向前画窗口，后画的内容显示在前面
            let Window{x,y,w,h}=self.windows[i];
            for j in (1..=10).rev(){
                c.panel(x-j,y-j+7,w+2*j,h+2*j,15+j,0x0b1430,9);
            }
            c.round(x,y,w,h,15,if i==1 {0x1b2a49} else {BG});
            let fg=if i==1 {WHITE} else {INK};
            c.dot(x+23,y+22,4,if self.order.last()==Some(&i) {0x2586ff} else {0xadbad0});
            c.text(x+37,y+28,1,fg,NAMES[i],200);
            for (j,action) in ["_","×"].iter().enumerate(){
                let u=x+w-56+32*j as i32;
                if inside(self.mouse.0,self.mouse.1,u-14,y+7,28,28) {c.round(u-13,y+8,26,26,7,if j==1 {0xff8290} else {0x9eb6de});}
                c.text(u-5,y+if j==0 {22} else {27},1,fg,action,20);
            }
            match i {
                0=>self.files_view(c,x,y),
                1=>self.terminal_view(c,x,y),
                2=>self.monitor(c,x,y),
                4=>self.editor.paint(c,x,y,self.order.last()==Some(&4),self.fault),
                _=>for j in 0..3 {
                    let u=x+30+j as i32*155;
                    c.round(u-4,y+67,140,92,4,if self.wall==j {BLUE} else {0xdce6f4});
                    c.thumb(u,y+71,j);
                    c.label(u+37,y+186,if self.wall==j {BLUE} else {INK},THEMES[j]);
                }
            }
        }
        c.panel(DOCK-15,632,426,80,23,0xc9e6ff,55);
        c.panel(DOCK-14,633,424,78,22,0x091731,185);
        let hover=dock(self.mouse.0,self.mouse.1);
        for (i,name) in NAMES.iter().enumerate(){
            let u=DOCK+7+i as i32*66;
            let mut v=644;
            if hover==Some(i){
                v-=5;
                c.round(u-24,588,102,33,9,INK);
                c.label(u+27-name.chars().count() as i32*7,610,WHITE,name);
            }
            c.icon(u,v,i);
            if i<5 && (self.order.contains(&i)||self.minimized[i]){
                c.round(u+19,701,14,3,1,if self.order.last()==Some(&i) {0x72e3ff} else {0xabbad9});
            }
        }
        if self.mouse.0>=1096 && self.mouse.1<38 {
            c.round(1017,45,121,32,8,INK);
            c.label(1040,66,WHITE,"关机   F12");
        }
        c.cursor(self.mouse.0,self.mouse.1);  // 先画完窗口再画 cursor，移到窗口上仍可见
        c.present();
    }
}

pub fn run(mouse:&mut keyboard::Mouse,disk:&mut crate::disk::Disk){
    let mut canvas=Canvas::new();
    canvas.boot();
    let mut d=Desk::new();
    d.fallback=disk.recovered;
    let mut retry=0;
    let mut dirty=true;
    let mut ready=false;
    let mut next=0;
    loop {
        let full=graphics::FULL.load(Ordering::Relaxed);
        if full {mouse.poll(|_,_,_,_|{});} else {  // 游戏运行时桌面不读键盘，把按键留给游戏
            mouse.poll(|x,y,down,wheel|{
                d.pointer(x,y,down,wheel);
                dirty=true;
            });
            let mut keys=[EventRecord::default();16];
            for _ in 0..8 {  // 一次读入不超过8批按键，一批上限16个
                let n=keyboard::keys(&mut keys);
                if n==0 {break;}
                for &e in &keys[..n] {d.key(e);}
                dirty=true;
            }
        }
        let rev=d.tty.revision;
        let dispatch=d.tty.switches;
        dirty |= d.tty.pump();  // 终端有新输出时标记画面待更新
        if minifs::pending() && trap::time()>=retry {  // 到了重试时间再把待保存的文件写盘
            let flash=minifs::flash();
            d.fault=disk.sync().is_err();
            if flash && !d.fault {
                d.flash_until=trap::time()+80000000;
                let _=console::write_line(format_args!("[Luma] pokemon.sav synced"));
            }
            if d.fault {
                retry=trap::time()+10000000;  // 写盘失败后等一秒再试，保留内存中的修改
                let _=console::write_line(format_args!("[Luma] disk write failed, retrying"));
            }
            dirty=true;
        }
        if d.tty.closed {
            if !d.fault && !d.block() {break;}
            d.tty=Terminal::start();
            d.saved=0;
            d.closing=false;
        }
        if rev!=d.tty.revision {  // 子任务结束回到 shell 后再读一次目录
            let selected=d.files.get(d.sel).map(|f| f.name.clone()).unwrap_or_default();
            d.refresh(&selected);
            d.shift=false;
            d.ctrl=false;
            if !d.editor.name.is_empty() && !d.editor.modified(){  // 编辑器有未保存的内容时不自动重载
                match d.files.iter().find(|f|f.name==d.editor.name && !f.binary) {
                    Some(f) if f.text!=d.editor.body()=>d.editor=Editor::open(f),
                    None=>d.hide(4,false),
                    _=>{}
                }
            }
        }
        let now=trap::time();
        let sec=(now-d.start)/10000000;
        if sec!=d.last {
            if d.order.contains(&2) && d.tty.switches!=d.saved {
                let _=console::write_line(format_args!("[Luma] monitor free={} tasks={} queues={} dispatch={}",pages::free_count(),task::count(),mq::count(),d.tty.switches-d.saved));
            }
            d.samples.rotate_left(1);
            d.samples[39]=((d.tty.switches-d.saved)/(sec-d.last)) as u32;  // 调度次数除以经过的秒数，图中显示调度次数 / 秒
            d.saved=d.tty.switches;
            d.last=sec;
            dirty=true;
        }
        if dirty && now>=next && !graphics::FULL.load(Ordering::Relaxed) {  // 只在画面有变化、到了刷新时间、FULL 未开启时重画
            d.paint(&mut canvas);
            if !ready {
                let _=console::write_line(format_args!("[Luma] ready {}x{} files={} free={}",W,H,d.files.len(),pages::free_count()));
                ready=true;
            }
            next=now+200000;  // 时钟为10 MHz，200000次对应20 ms
            dirty=false;
        }
        if !dirty && dispatch==d.tty.switches && task::next_event(trap::time()).is_some() {sched::idle();}  // 桌面和任务没有变化时，等下一次时钟
    }
}

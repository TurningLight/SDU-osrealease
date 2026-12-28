use alloc::{format,string::String,vec::Vec};
use crate::{console,desktop::{button,inside},minifs::{self,Change,Item},screen::*};

const ROWS:usize=17;
const COLS:usize=69;
const LIMIT:usize=100*1024;
fn width(c:char)->usize{ match c {'\t'=>4,_ if c.is_ascii()=>1,_=>2} }
fn columns(s:&str)->usize{ s.chars().map(width).sum() }

#[derive(Default)]
pub struct Editor {
    pub name:String,
    base:String,  // 打开或上次保存时的原文
    body:String,  // 正在编辑的内容，保存之前只改这里
    pos:usize,  // 编辑时记字节数，显示时按字形的格数确定列数
    lines:Vec<usize>,
    top:usize,
    left:usize,
    goal:Option<usize>,
    msg:&'static str,
    pub confirm:bool,
    copy:Option<String>,
}
pub enum Action { Nothing, Close, Saved }

impl Editor {
    pub fn open(file:&Item)->Self{
        let mut ed=Self {name:file.name.clone(),base:file.text.clone(),body:file.text.clone(),..Self::default()};
        ed.index();
        let _=console::write_line(format_args!("[Luma] editor open {} bytes={}",ed.name,ed.body.len()));
        ed
    }
    pub fn body(&self)->&str{ &self.body }
    pub fn modified(&self)->bool{ self.body!=self.base }  // 当前内容和原文不同时标记为未保存
    pub fn warn(&mut self){
        self.confirm=true;
        self.copy=None;
        let _=console::write_line(format_args!("[Luma] unsaved {}",self.name));
    }
    fn index(&mut self){
        self.lines.clear();
        self.lines.push(0);
        self.lines.extend(self.body.match_indices('\n').map(|(i,_)|i+1));  // 按行记下起始字节，查找一行不必从头开始
    }
    fn row(&self)->usize{ self.lines.partition_point(|&p|p<=self.pos)-1 }
    fn col(&self)->usize{ columns(&self.body[self.lines[self.row()]..self.pos]) }
    fn end(&self,row:usize)->usize{
        let Some(&at)=self.lines.get(row+1) else {return self.body.len();};
        if at>=2 && self.body.as_bytes()[at-2]==13 {at-2} else {at-1}
    }
    fn at(&self,row:usize,col:usize)->usize{
        let mut pos=self.lines[row];
        let mut n=0;
        for ch in self.body[pos..self.end(row)].chars(){
            n+=width(ch);
            if n>col {break;}
            pos+=ch.len_utf8();
        }
        pos
    }
    fn prev(&self)->usize{
        let row=self.row();
        if self.pos==self.lines[row] && row>0 {self.end(row-1)}
        else {self.body[..self.pos].char_indices().next_back().map_or(0,|(i,_)|i)}  // 向前移动一个完整的字，不能只退一个字节
    }
    fn next(&self)->usize{
        let row=self.row();
        if self.pos==self.end(row) {self.lines.get(row+1).copied().unwrap_or(self.body.len())}
        else {self.pos+self.body[self.pos..].chars().next().unwrap().len_utf8()}  // 向右走一个字，加上这个字的 UTF-8 字节数
    }
    fn reveal(&mut self){
        let (a,b)=(self.row(),self.col());
        self.top=self.top.min(a).max((a+1).saturating_sub(ROWS));
        self.left=self.left.min(b).max((b+1).saturating_sub(COLS));
    }
    pub fn scroll(&mut self,wheel:i32){
        self.top=(self.top as i32-wheel*3).clamp(0,self.lines.len().saturating_sub(ROWS) as i32) as usize;
    }
    fn save(&mut self)->Action{
        self.confirm=false;
        let target=self.copy.as_ref().unwrap_or(&self.name);
        if self.copy.is_some(){
            if let Err(e)=minifs::change(target,Change::New) {  // 另存为先创建新文件，重名时保留当前内容
                self.msg=match e {-17=>"名称已存在",-28=>"目录已满",_=>"文件名无效"};
                return Action::Nothing;
            }
        } else if !minifs::list().iter().any(|f|f.name==self.name && !f.binary && f.text==self.base) {
            self.msg="原文件已更改，请另存为";  // 终端已改名或改写原文件时保留编辑内容，请用户另存为
            let _=console::write_line(format_args!("[Luma] editor conflict {}",self.name));
            return Action::Nothing;
        }
        if minifs::change(target,Change::Save(&self.body)).is_err(){  // 先更新内存文件，桌面再统一写入磁盘
            self.msg="写入失败，请另存为";
            return Action::Nothing;
        }
        if let Some(name)=self.copy.take(){self.name=name;}
        self.base.clone_from(&self.body);  // 保存成功后用当前内容作为新的原文
        self.msg="";
        let _=console::write_line(format_args!("[Luma] file Write {} bytes={}",self.name,self.body.len()));
        Action::Saved
    }
    pub fn key(&mut self,k:u16,b:u8,ctrl:bool)->Action{
        if k==1 {
            self.confirm=false;
            self.copy=None;
            self.msg="";
        } else if let Some(name)=self.copy.as_mut(){
            self.msg="";
            match k {
                28=>return self.save(),
                14=>{name.pop();}
                _ if b>=32 && name.len()<48=>name.push(b as char),
                _=>{}
            }
        } else if ctrl && k==31 || self.confirm && k==28 {return self.save();}
        else if !self.confirm {
            self.msg="";
            if !matches!(k,103|108|104|109){self.goal=None;}
            match k {
                105=>self.pos=self.prev(),
                106=>self.pos=self.next(),
                102=>self.pos=if ctrl {0} else {self.lines[self.row()]},
                107=>self.pos=if ctrl {self.body.len()} else {self.end(self.row())},
                103|108|104|109=>{
                    let col=self.goal.unwrap_or_else(||self.col());
                    self.goal=Some(col);
                    let step=match k {103=>-1,108=>1,104=>-(ROWS as i32),_=>ROWS as i32};
                    let row=(self.row() as i32+step).clamp(0,self.lines.len() as i32-1);
                    self.pos=self.at(row as usize,col);
                }
                14|111=>{
                    let (start,end)=if k==14 {(self.prev(),self.pos)} else {(self.pos,self.next())};  // 退格删左边一个字，Delete 删右边一个字
                    self.body.drain(start..end);
                    self.pos=start;
                    self.index();
                }
                _ if !ctrl && (b>=32 || k==28)=>{
                    if self.body.len()<LIMIT {
                        self.body.insert(self.pos,if k==28 {'\n'} else {b as char});
                        self.pos+=1;
                        self.index();
                    } else {self.msg="已达到 100 KiB 上限";}
                }
                _=>{}
            }
            self.reveal();
        }
        Action::Nothing
    }
    pub fn modal(&self)->bool{ self.confirm || self.copy.is_some() }
    pub fn click(&mut self,x:i32,y:i32)->Action{
        if self.modal(){
            if inside(x,y,470,285,86,32){return self.save();}
            if inside(x,y,376,285,86,32){self.key(1,0,false);}
            else if self.confirm && inside(x,y,166,285,86,32){return Action::Close;}
        } else if inside(x,y,612,49,88,32){return self.save();}
        else if inside(x,y,513,49,88,32){self.copy=Some(String::new());self.msg="";}
        else if inside(x,y,12,94,688,357){
            let row=(self.top+((y-94)/21) as usize).min(self.lines.len()-1);
            self.pos=self.at(row,self.left+((x-68).max(0)/9) as usize);
            self.goal=None;
            self.reveal();
        }
        Action::Nothing
    }
    pub fn paint(&self,c:&mut Canvas,x:i32,y:i32,active:bool,fault:bool){
        let dirty=self.modified();
        c.text(x+22,y+71,2,INK,&self.name,438);
        button(c,x+513,y+49,88,"另存为",0xe3edff,BLUE);
        button(c,x+612,y+49,88,"保存",BLUE,WHITE);
        c.round(x+12,y+90,696,366,9,WHITE);
        c.rect(x+59,y+96,1,354,0xe5ebf6);
        let row=self.row();
        for i in self.top..self.lines.len().min(self.top+ROWS){  // 只画窗口中可见的行，长文件不必一次画完
            let v=y+94+21*(i-self.top) as i32;
            if row==i {c.rect(x+61,v,637,21,0xeff6ff);}
            let num=format!("{}",i+1);
            c.text(x+53-num.len() as i32*9,v+16,2,if row==i {BLUE} else {0x889bb5},&num,54);
            let mut col=0;
            for ch in self.body[self.lines[i]..self.end(i)].chars(){
                let w=width(ch);
                if col+w>self.left+COLS {break;}
                if col>=self.left && ch!='\t' {
                    c.text(x+72+9*(col-self.left) as i32,v+16,2,INK,ch.encode_utf8(&mut [0;4]),18);
                }
                col+=w;
            }
            if row==i && active {c.rect(x+71+9*(self.col()-self.left) as i32,v+2,2,18,BLUE);}
        }
        if self.lines.len()>ROWS {
            let h=(351*ROWS/self.lines.len()).max(12);
            c.round(x+700,y+97+((351-h)*self.top/(self.lines.len()-ROWS)) as i32,4,h as i32,2,0xb3c3dc);
        }
        let (color,state)=if fault {(0xbc364b,"磁盘写入失败")} else if !self.msg.is_empty(){(0xbc364b,self.msg)}
            else if dirty {(0xb06400,"未保存")} else {(0x06796b,"已保存")};
        c.dot(x+26,y+480,4,color);
        c.label(x+38,y+485,color,state);
        c.label(x+235,y+485,MUTED,&format!("第 {} 行    第 {} 列      {} B",row+1,self.col()+1,self.body.len()));
        c.label(x+561,y+485,MUTED,"Ctrl + S   保存");
        if self.modal(){
            c.panel(x+1,y+43,718,457,11,0x142441,103);
            c.round(x+142,y+161,436,177,15,WHITE);
            if let Some(name)=&self.copy{
                c.text(x+166,y+196,1,INK,"另存为",150);
                c.round(x+166,y+210,390,42,7,BG);
                let start=name.len().saturating_sub(40);
                let end=c.text(x+177,y+236,2,INK,&name[start..],370);
                c.rect(end+1,y+221,2,20,BLUE);
                c.label(x+166,y+275,0xbc364b,self.msg);
            } else {
                c.text(x+166,y+202,1,INK,"文件尚未保存",350);
                c.label(x+166,y+241,MUTED,"保存后可继续操作。放弃修改将丢失本次编辑。");
                button(c,x+166,y+285,86,"放弃修改",0xffe8e8,0xb8384c);
            }
            button(c,x+376,y+285,86,"取消",BG,MUTED);
            button(c,x+470,y+285,86,"保存",BLUE,WHITE);
        }
    }
}

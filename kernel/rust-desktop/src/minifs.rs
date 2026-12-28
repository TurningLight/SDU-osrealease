mod ram {
include!("../../rust-kernel/src/minifs.rs");  // 复用课程版的内存文件系统，另加桌面编辑和写盘功能
use alloc::{string::String,vec::Vec};

#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub size: usize,
    pub binary: bool,
    pub text: String,
}
pub fn list() -> Vec<Item>{
    ROOT.with(|r| {
        let root = r.unwrap();
        let mut files = Vec::new();
        for i in 0..root.count {
            let e = root.entry(i);
            if e.state != 1 {continue;}
            let name = String::from_utf8_lossy(&e.name[..e.name_length as usize]).into_owned();
            let size = e.file_length as usize;
            let data = unsafe {slice::from_raw_parts((root.address + e.data_offset as usize) as *const u8, size.min(root.slot as usize))};
            let binary = !writable(i) || size > root.slot as usize || data.iter().any(|&c| c < 32 && !matches!(c,9|10|13)) || core::str::from_utf8(data).is_err();
            let text = if binary {String::new()} else {String::from_utf8_lossy(data).into_owned()};
            files.push(Item {name,size,binary,text});
        }
        files.sort_by(|a,b| (a.binary,&a.name).cmp(&(b.binary,&b.name)));
        files
    })
}

pub enum Change<'a> { New, Rename(&'a str), Save(&'a str), Remove }

pub fn change(name: &str, op: Change) -> Result<(),i32>{
    if name=="pokemon.sav" {return Err(-1);}  // 游戏存档只能给游戏写入
    if !valid_name(name.as_bytes()) {return Err(-22);}
    let result=ROOT.with(|r| {
        let root = r.ok_or(-2)?;
        let found = root.find(name.as_bytes());
        let (i,mut e) = if matches!(op,Change::New) {
            if found.is_some() {return Err(-17);}
            let i = (0..root.count).find(|&i| {
                let e = root.entry(i);
                e.state==0 && e.capacity==root.slot
            }).ok_or(-28)?;
            (i,root.entry(i))
        } else {found.ok_or(-2)?};
        if !writable(i) {return Err(-1);}
        let new = match op {
            Change::New => name,
            Change::Rename(new) => {
                if !valid_name(new.as_bytes()) {return Err(-22);}
                if root.find(new.as_bytes()).is_some_and(|(j,_)| i != j) {return Err(-17);}
                new
            }
            Change::Remove => {root.remove(i); return Ok(());}
            Change::Save(body) => {
                if body.len() > e.capacity as usize {return Err(-27);}  // 先检查文件容量，超过上限时保留原文
                unsafe {ptr::copy_nonoverlapping(body.as_ptr(),(root.address+e.data_offset as usize) as *mut u8,body.len());}
                e.file_length = body.len() as u32;
                name
            }
        };
        e.name.fill(0);
        e.name[..new.len()].copy_from_slice(new.as_bytes());
        e.name_length = new.len() as u8;
        e.state = 1;
        root.store(i,e);
        Ok(())
    });
    if result.is_ok(){changed();}  // 操作成功后记下有修改，等桌面写盘
    result
}

use core::sync::atomic::{AtomicBool,AtomicU32,Ordering};
static MASK:AtomicU32=AtomicU32::new(0);  // 一个 bit 对应一个文件，1为可写
static FLASH:AtomicBool=AtomicBool::new(false);
pub fn flash()->bool{ FLASH.load(Ordering::Relaxed) }
static DIRTY:AtomicBool=AtomicBool::new(false);  // 标记内存已更新、磁盘待写入的状态
pub fn pending()->bool{ DIRTY.load(Ordering::Relaxed) }
pub fn changed(){ DIRTY.store(true,Ordering::Relaxed); }
pub fn synced(){ FLASH.store(false,Ordering::Relaxed); DIRTY.store(false,Ordering::Relaxed); }
fn writable(i:u32)->bool{ MASK.load(Ordering::Relaxed)&(1<<i)!=0 }
pub fn prepare(){
    ROOT.with(|r|{
        let root=r.unwrap();
        assert!(root.count<=32);
        let mut mask=0;
        for i in 0..root.count {
            let e=root.entry(i);
            let name=&e.name[..e.name_length as usize];
            if e.state==0 || name==b"notes" || name==b"pokemon.sav" {mask|=1<<i;}  // 只把空的文件区、示例文件和游戏存档标为可写
        }
        MASK.store(mask,Ordering::Relaxed);
    });
}
pub fn request(space:&Space,number:u64,args:[u64;4])->Result<u64,i32>{
    let write=matches!(number,1028|1029|1031|1037) && MASK.load(Ordering::Relaxed)!=0;
    let mut game=false;
    if write && number!=1028 {
        let (name,n)=user_name(space,args[0],args[1])?;
        let file=&name[..n];
        let (i,_)=ROOT.with(|r|r.unwrap().find(file)).ok_or(-2)?;
        game=file==b"pokemon.sav";
        if !writable(i) || game && (number!=1031 || args[3]!=131072){return Err(-1);}  // 游戏只能一次写入完整的128 KiB存档
    }
    let result=dispatch(space,number,args);
    if write && result.is_ok(){
        if game {FLASH.store(true,Ordering::Relaxed);}
        changed();
    }
    result
}
pub fn pack()->Vec<u8>{
    ROOT.with(|r|{
        let root=r.unwrap();
        let mut data=Vec::new();
        data.extend_from_slice(&MASK.load(Ordering::Relaxed).to_le_bytes());  // 先保存可写标记，再按目录中的次序保存文件名、长度和内容
        for i in (0..root.count).filter(|&i|writable(i)){
            let e=root.entry(i);
            data.push(e.name_length);
            data.extend_from_slice(&e.name[..e.name_length as usize]);
            data.extend_from_slice(&e.file_length.to_le_bytes());
            let body=unsafe {slice::from_raw_parts((root.address+e.data_offset as usize) as *const u8,e.file_length as usize)};
            data.extend_from_slice(body);
        }
        data
    })
}
pub fn restore(mut data:&[u8])->Option<()>{
    ROOT.with(|r|{
        let root=r.unwrap();
        if data.get(..4)?!=MASK.load(Ordering::Relaxed).to_le_bytes(){return None;}  // 恢复前检查可写标记有无变化
        data=&data[4..];
        let mut rows=Vec::new();
        for i in (0..root.count).filter(|&i|writable(i)){
            let mut e=root.entry(i);
            let n=*data.first()? as usize;
            let name=data.get(1..1+n)?;
            let size=u32::from_le_bytes(data.get(1+n..5+n)?.try_into().ok()?);
            let body=data.get(5+n..5+n+size as usize)?;
            data=&data[5+n+size as usize..];
            if size>e.capacity || n==0 && size!=0 {return None;}
            if &e.name[..e.name_length as usize]==b"pokemon.sav" && (name!=b"pokemon.sav" || size!=131072){return None;}
            if n>0 && (!valid_name(name) || root.find(name).is_some_and(|(j,_)|!writable(j))
                || rows.iter().any(|(_,a,_):&(u32,Entry,&[u8])|&a.name[..a.name_length as usize]==name)){return None;}
            e.name.fill(0);
            e.name[..n].copy_from_slice(name);
            e.name_length=n as u8;
            e.file_length=size;
            e.state=u8::from(n!=0);
            rows.push((i,e,body));  // 先检查、记录，有错误时不改原目录
        }
        if !data.is_empty(){return None;}
        for (i,e,body) in rows {  // 整份内容检查完再更新内存文件
            unsafe {ptr::copy_nonoverlapping(body.as_ptr(),(root.address+e.data_offset as usize) as *mut u8,body.len());}
            root.store(i,e);
        }
        Some(())
    })
}
}
pub(crate) use ram::{Item,Change,change,list,prepare,pending,flash,changed,synced,pack,restore,request as dispatch,
    user_name,load_program,course_mount,oslab_minifs_unmount,oslab_minifs_lookup};

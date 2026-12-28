use alloc::{collections::VecDeque,vec::Vec,string::String};
use crate::{runtime::KernelCell,task,console,lab_api,minifs,graphics};
use core::sync::atomic::Ordering;

static INPUT: KernelCell<VecDeque<u8>> = KernelCell::new(VecDeque::new());  // 窗口输入的命令从这里交给 shell
static OUTPUT: KernelCell<VecDeque<u8>> = KernelCell::new(VecDeque::new());  // 程序的输出先放到队列里，桌面再按行显示

pub fn read() -> i32{ INPUT.with(|q| q.pop_front().map_or(-1,i32::from)) }
pub fn write(b: u8){
    OUTPUT.with(|q| {
        if q.len() == 8192 {q.pop_front();}
        q.push_back(b);
    });
}
pub fn send(bytes: &[u8]){
    INPUT.with(|q| if bytes.len() + q.len() <= 4096 {q.extend(bytes)});  // 队列空间不足时不放入这批输入，避免丢失命令后面的字节
}

pub struct Terminal {
    pub id: u64,
    pub lines: VecDeque<Vec<u8>>,
    pub offset: usize,
    pub owner: u64,
    pub switches: u64,
    pub closed: bool,
    pub revision:u64,
}

impl Terminal {
    pub fn start() -> Self{
        OUTPUT.with(|q| q.clear());
        INPUT.with(|q| q.clear());
        let mut file = core::ptr::null();
        let mut len = 0;
        let mut id = 0;
        let arg = lab_api::OslabArgument {bytes:b"shell".as_ptr(),length:5};
        assert_eq!(unsafe {minifs::oslab_minifs_lookup(arg.bytes,5,&mut file,&mut len)},0);
        assert_eq!(unsafe {task::oslab_task_create_args(file,len,1,&arg,&mut id)},0);  // 从 MiniFS 读出 shell，创建用户任务
        assert_eq!(task::oslab_task_set_stdin_owner(id),0);  // 先把输入给 shell，执行命令时再交给子任务
        let _ = console::write_line(format_args!("[Luma] shell pid={}",id));
        Self {id,lines:VecDeque::from([Vec::new()]),offset:0,owner:id,switches:0,closed:false,revision:0}
    }

    pub fn pump(&mut self) -> bool{
        if self.closed {return false;}
        let mut dirty = false;
        for _ in 0..4 {  // 一次不超过4步，给窗口和按键留出时间
            if !task::step(){break;}
            self.switches += 1;
            let owner = task::stdin_owner();
            if owner != self.owner {
                if owner==self.id {
                    self.revision+=1;  // 输入交回 shell，记录这次变化，桌面可以更新目录
                    OUTPUT.with(|q| {
                        let last=q.back().copied().or_else(||self.lines.back().unwrap().last().copied());
                        if last.is_some_and(|b| b!=10){q.push_back(10);}
                    });
                }
                let _ = console::write_line(format_args!("[Luma] foreground={} free={}",owner,crate::pages::free_count()));
                self.owner = owner;
                if owner == self.id || owner == 0 {graphics::FULL.store(false,Ordering::Relaxed);}  // 游戏退出后恢复桌面显示和键盘输入
                dirty = true;
            }
            if !task::is_live(self.id) {
                let (mut code,mut reason)=(0,0);
                assert_eq!(unsafe {task::oslab_task_join(self.id,&mut code,&mut reason)},0);  // shell 结束后取退出状态，关闭窗口仍可保留任务
                self.closed = true;
                break;
            }
        }
        OUTPUT.with(|q| {
            dirty |= !q.is_empty();
            while let Some(b)=q.pop_front() {
                self.offset=0;
                match b {
                    10 => {
                        let line=String::from_utf8_lossy(self.lines.back().unwrap());
                        let _=console::write_line(format_args!("[tty] {}",line));
                        self.lines.push_back(Vec::new());
                    }
                    8 | 127 => {self.lines.back_mut().unwrap().pop();}  // 退格或删除时从这一行删一个字节
                    32..=126 | 128..=255 => {
                        if self.lines.back().unwrap().len()>=1024 {self.lines.push_back(Vec::new());}
                        self.lines.back_mut().unwrap().push(b);
                    }
                    _=>{}
                }
                if self.lines.len()>160 {self.lines.pop_front();}  // 只留后160行，避免长时间输出用完内存
            }
        });
        dirty || self.closed
    }
}

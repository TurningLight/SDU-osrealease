use alloc::vec::Vec;
use core::{ffi::c_void, ptr};
use crate::{console, elf, lab_api, pages, runtime, trap::Frame, user};

const SLOTS: usize = 8;  // 实验7，最多同时保留八个任务，结束后释放的槽位可以再用

#[derive(Clone, Copy)]
enum State { Ready, Running, Sleeping(u64, u64), Reading(u64, u64), MessageWaiting, Done(lab_api::OslabUserResult) }

struct Task {
    id: u64,
    program: elf::Program,
    state: State,
    continuation: Option<Frame>,  // 实验6，保存暂停时的寄存器和下一条指令地址，首次运行时为空
    message: Option<(u64, u64)>,  // 实验8，阻塞接收时记下队列号和用户缓冲区地址
    parent: Option<u64>,
    automatic: bool,
    joining: bool,  // 有人正在等这个任务的退出结果，就要留给 join 收取
}

struct Tasks {
    next: u64,  // 下一个任务号单独递增，复用槽位也不会把新任务认成旧任务
    current: Option<usize>,
    items: [Option<Task>; SLOTS],
    queue: [usize; SLOTS],
    head: usize,
    length: usize,
    stdin: u64,  // 只有这个任务号能从标准输入读数据，0表示当前无人持有
}

impl Tasks {
    fn push(&mut self, slot: usize){
        assert!(self.length < SLOTS);
        self.queue[(self.head + self.length) % SLOTS] = slot;  // 新就绪的任务放队尾，取模后可以绕回数组开头
        self.length += 1;
    }
    fn pop(&mut self) -> Option<usize>{
        if self.length == 0 {return None;}
        let slot = self.queue[self.head];  // 每次从队头取一个槽位，保证先排队的先运行
        self.head = (self.head + 1) % SLOTS;
        self.length -= 1;
        Some(slot)
    }
    fn index(&self, id: u64) -> Option<usize>{ self.items.iter().position(|t| t.as_ref().is_some_and(|t| t.id == id)) }
    fn running(&self) -> &Task{ self.items[self.current.expect("running slot")].as_ref().unwrap() }
    fn running_mut(&mut self) -> &mut Task{ self.items[self.current.expect("running slot")].as_mut().unwrap() }

    fn live(&self, id: u64) -> bool{ self.index(id).is_some_and(|i| !matches!(self.items[i].as_ref().unwrap().state, State::Done(_))) }

    fn change_stdin(&mut self, id: u64){
        let old = self.stdin;
        if old == id {return;}
        self.stdin = id;
        if let Some(i) = self.index(old) {
            if matches!(self.items[i].as_ref().unwrap().state, State::Reading(_, _)) {self.wake(i, Err(-9));}  // 旧前台还在等输入就以 -9 唤醒，不能让它拿走新前台的字节
        }
    }

    fn ready_message(&mut self, id: u64){
        if let Some(i) = self.index(id) {
            let t = self.items[i].as_mut().unwrap();
            if matches!(t.state, State::MessageWaiting) {
                t.state = State::Ready;
                self.push(i);
            }
        }
    }

    fn wake(&mut self, slot: usize, result: Result<u64, i32>){
        let t = self.items[slot].as_mut().unwrap();
        t.continuation.as_mut().expect("waiting user frame").x[10] = result.unwrap_or_else(|e| e as i64 as u64);  // 写回保存现场中的 a0，任务恢复后能直接拿到系统调用结果
        t.state = State::Ready;
        self.push(slot);
    }

    fn poll(&mut self){
        let now = crate::trap::time();
        let mut due: Vec<_> = self.items.iter().enumerate().filter_map(|(i, t)| {
            let t = t.as_ref()?;
            match t.state {
                State::Sleeping(deadline, _) if crate::sched::reached(now, deadline) => Some((now.wrapping_sub(deadline), t.id, i)),
                _ => None,
            }
        }).collect();
        due.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));  // 先唤醒到期更早的任务，同时到期时任务号小的先运行
        for (_, _, i) in due {
            let t = self.items[i].as_ref().unwrap();
            let State::Sleeping(_, remainder) = t.state else {unreachable!()};
            let result = if remainder == 0 {Ok(0)} else {
                unsafe { t.program.space.copy([0u8; 16].as_ptr().cast_mut(), remainder, 16, true) }.map(|_| 0)
            };
            self.wake(i, result);
        }
        for i in 0..SLOTS {
            let Some(t) = self.items[i].as_ref() else {continue;};
            let State::Reading(address, count) = t.state else {continue;};
            let result = if self.stdin != t.id {Some(Err(-9))}
            else if let Err(e) = t.program.space.validate(address, count, true) {Some(Err(e))}  // 等待期间映射可能改变，取走串口字节之前重新检查缓冲区
            else {
                let byte = crate::uart::oslab_uart_try_get();
                if byte < 0 {None} else {
                    Some(unsafe { t.program.space.copy([byte as u8].as_ptr().cast_mut(), address, 1, true) }.map(|_| 1))
                }
            };
            if let Some(result) = result {self.wake(i, result);}
        }
        for i in 0..SLOTS {
            let Some(t) = self.items[i].as_ref() else {continue;};
            if matches!(t.state, State::MessageWaiting) && crate::mq::available(t.message.unwrap().0) {
                let id = t.id;
                self.ready_message(id);
            }
        }
    }
}

static TASKS: runtime::KernelCell<Tasks> = runtime::KernelCell::new(Tasks {
    next: 1, current: None, items: [const { None }; SLOTS], queue: [0; SLOTS], head: 0, length: 0, stdin: 0,
});

pub fn current() -> bool{ TASKS.with(|s| s.current.is_some()) }
pub fn current_id() -> u64{ TASKS.with(|s| s.running().id) }
pub fn is_live(id: u64) -> bool{ TASKS.with(|s| s.live(id)) }
pub fn wake_message(id: u64){ TASKS.with(|s| s.ready_message(id)); }
pub(crate) fn stdin_owner() -> u64{ TASKS.with(|s| s.stdin) }
pub(crate) fn capacity() -> usize{SLOTS}
pub(crate) fn waiting_message(id: u64) -> bool{
    TASKS.with(|s| s.index(id).is_some_and(|i| matches!(s.items[i].as_ref().unwrap().state, State::MessageWaiting)))
}
pub(crate) fn waiting_input(id: u64) -> bool{
    TASKS.with(|s| s.index(id).is_some_and(|i| matches!(s.items[i].as_ref().unwrap().state, State::Reading(_, _))))
}
pub fn argc() -> u64{ TASKS.with(|s| s.running().program.argc) }
pub fn continuation() -> Option<Frame>{ TASKS.with(|s| s.running().continuation) }

pub fn suspend(frame: &Frame){
    TASKS.with(|s| {
        let t = s.running_mut();
        t.continuation = Some(*frame);  // 拷贝整份现场，下一次陷阱可以复用内核栈
        if matches!(t.state, State::Running) {t.state = State::Ready;}  // 让出和抢占后重新就绪，睡眠或等输入的任务继续阻塞
    });
}

//先找槽和装载，成功后才分配任务号
fn create(file: &[u8], arguments: Option<&[Vec<u8>]>) -> Result<u64, i32>{
    let slot = TASKS.with(|s| {
        if s.next > i64::MAX as u64 {return Err(-75);}
        s.items.iter().position(Option::is_none).ok_or(-11)
    })?;
    let mut program = elf::load(file)?;
    if let Some(arguments) = arguments {
        if let Err(e) = crate::args::install(&mut program, arguments) {program.release(); return Err(e);}  // 参数放不进用户栈就撤销刚装好的程序
    }
    Ok(TASKS.with(|s| {
        let id = s.next;
        s.next += 1;
        s.items[slot] = Some(Task { id, program, state: State::Ready, continuation: None, message: None, parent: None, automatic: false, joining: false });
        s.push(slot);
        id
    }))
}

unsafe fn create_raw(file: *const u8, bytes: u64, out: *mut u64, arguments: Option<(u64, *const lab_api::OslabArgument)>) -> i32{
    let _irq = pages::Irq::off();
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    unsafe { out.write(0) };  // 预先清空输出，创建失败时调用者不会误用上次的任务号
    if file.is_null() || bytes > isize::MAX as u64 {return -22;}
    let args = match arguments {
        Some((count, pointer)) => match unsafe { crate::args::read(count, pointer) } {Ok(a) => Some(a), Err(e) => return e},
        None => None,
    };
    match create(unsafe { core::slice::from_raw_parts(file, bytes as usize) }, args.as_deref()) {
        Ok(id) => {unsafe { out.write(id) }; 0}
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_task_create(file: *const u8, bytes: u64, out: *mut u64) -> i32{ unsafe { create_raw(file, bytes, out, None) } }

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_task_create_args(file: *const u8, bytes: u64, count: u64, args: *const lab_api::OslabArgument, out: *mut u64) -> i32{
    unsafe { create_raw(file, bytes, out, Some((count, args))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_task_address_space(id: u64, out: *mut *mut c_void) -> i32{
    let _irq = pages::Irq::off();
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    TASKS.with(|s| {
        let Some(i) = s.index(id) else {return -2;};
        let t = s.items[i].as_mut().unwrap();
        unsafe { out.write((&mut *t.program.space as *mut crate::memory::Space).cast()) };
        0
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_task_run_once() -> i32{  //run_once 进入用户态，join等指定任务结束、取出并释放
    let _irq = pages::Irq::off();
    let (i, space, entry, sp) = loop {
        let pending = TASKS.with(|s| {
            if s.current.is_some() {return Err(-16);}
            s.poll();
            while let Some(i) = s.pop() {
                let t = s.items[i].as_mut().unwrap();
                assert!(matches!(t.state, State::Ready));
                if let Some((queue, address)) = t.message {
                    let result = crate::mq::receive(t.id, queue, &t.program.space, address);  // 被唤醒只说明队列有变化，重试时要重新检查队列和写入地址
                    if matches!(result, Ok(false)) {t.state = State::MessageWaiting; continue;}  // 如果消息已被别的任务取走就继续等，先运行其他就绪任务
                    t.message = None;
                    t.continuation.as_mut().unwrap().x[10] = match result {
                        Ok(true) => 0,
                        Err(e) => {crate::mq::remove_waiter(t.id); e as i64 as u64}
                        _ => unreachable!(),
                    };
                }
                t.state = State::Running;
                s.current = Some(i);
                return Ok(Some((i, (&mut *t.program.space as *mut crate::memory::Space).cast::<c_void>(), t.program.entry, t.program.sp)));
            }
            Ok(None)
        });
        match pending {Ok(Some(t)) => break t, Err(e) => return e, Ok(None) => {}}
        if !TASKS.with(|s| s.items.iter().flatten().any(|t| !matches!(t.state, State::Done(_)))) {return 0;}
        crate::sched::idle();  // 还有任务没结束但都在等事件，交给调度时钟唤醒
    };
    let mut result = lab_api::OslabUserResult { status: 0, reason: 0 };
    let rc = unsafe { user::execute_task(space, entry, sp, &mut result) };  // 实验5，从这里进入用户态，返回时区分暂停、退出和异常
    let reclaim = TASKS.with(|s| {
        s.current = None;
        let (id, parent, automatic, joining, ready, exited) = {
            let t = s.items[i].as_mut().unwrap();
            let exited = rc == 0 && result.reason != 3;  // 原因3代表暂时交回 CPU，保留程序和地址空间
            if exited {t.state = State::Done(result); t.continuation = None;}
            else if rc != 0 {t.state = State::Ready;}
            (t.id, t.parent, t.automatic, t.joining, matches!(t.state, State::Ready), exited)
        };
        if exited {
            if s.stdin == id {s.change_stdin(parent.filter(|&p| s.live(p)).unwrap_or(0));}  // 前台子任务结束后交还给仍在运行的父任务，父任务已走就清空
            for t in s.items.iter_mut().flatten() {
                if t.parent == Some(id) {t.parent = None;}
            }
            for waiter in crate::mq::on_exit(id, result.status, result.reason) {s.ready_message(waiter);}  // 先生成完成通知并唤醒接收者，再回收子任务占用的资源
        }
        s.poll();
        if ready {s.push(i);}  // 让出或被抢占的任务排到队尾，下一轮其他任务也有机会运行
        if exited && automatic && !joining {s.items[i].take()} else {None}  // 没人等待收取结果的自动回收任务可以立即腾出槽位
    });
    if let Some(task) = reclaim {task.program.release();}
    rc
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_task_run() -> i32{
    while TASKS.with(|s| s.items.iter().flatten().any(|t| !matches!(t.state, State::Done(_)))) {
        let rc = oslab_task_run_once();
        if rc != 0 {return rc;}
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_task_join(id: u64, status: *mut i32, reason: *mut u32) -> i32{
    let _irq = pages::Irq::off();
    if status.is_null() || reason.is_null() || (status as usize) % 4 != 0 || (reason as usize) % 4 != 0 {return -22;}
    let claim = TASKS.with(|s| {
        if s.current.is_some() {return Err(-16);}
        let i = s.index(id).ok_or(-2)?;
        s.items[i].as_mut().unwrap().joining = true;  // 认领结果，避免任务刚退出就被自动清理
        Ok(())
    });
    if let Err(e) = claim {return e;}
    loop {
        let ready = TASKS.with(|s| {
            if s.current.is_some() {return Err(-16);}
            let i = s.index(id).ok_or(-2)?;
            Ok(matches!(s.items[i].as_ref().unwrap().state, State::Done(_)))
        });
        match ready {Err(e) => return e, Ok(true) => break, Ok(false) => {let rc = oslab_task_run_once(); if rc != 0 {return rc;}}}  // 直接 join 一个尚未结束的任务时，循环推进调度直到它结束
    }
    let task = TASKS.with(|s| {let i = s.index(id).unwrap(); s.items[i].take().unwrap()});  // 取走任务同时清空槽位，第二次 join 就找不到这个任务号
    let State::Done(result) = task.state else {unreachable!()};
    task.program.release();
    unsafe { status.write(result.status as i32); reason.write(result.reason as u32) };
    0
}

pub fn write(fd: u64, address: u64, count: u64) -> Result<u64, i32>{
    if fd != 1 && fd != 2 {return Err(-9);}  // write 只接受标准输出和标准错误
    TASKS.with(|s| {
        let t = s.running();
        t.program.space.validate(address, count, false)?;  // 先核对整个范围，防止下一页无效却已经输出了上一页的内容
        let mut buffer = [0u8; 128];
        let mut done = 0;
        while done < count {
            let size = (count - done).min(buffer.len() as u64);  // 每次最多拷贝128字节，长输出也不用在内核栈上放整段数据
            unsafe { t.program.space.copy(buffer.as_mut_ptr(), address + done, size, false)? };
            for &byte in &buffer[..size as usize] {console::put(byte);}
            done += size;
        }
        Ok(count)
    })
}

pub fn brk(requested: u64) -> u64{ TASKS.with(|s| s.running_mut().program.space.set_brk(requested)) }  // 实验6，堆尾跟着当前任务的地址空间走

pub fn send_message(queue: u64, address: u64) -> Result<(), i32>{
    let waiter = TASKS.with(|s| {
        let t = s.running();
        crate::mq::send(t.id, queue, || {
            let mut bytes = [0u8; 72];  // 先取入固定的72字节消息，发送者身份另外由内核填写
            unsafe { t.program.space.copy(bytes.as_mut_ptr(), address, 72, false)? };
            Ok(unsafe { bytes.as_ptr().cast::<crate::abi::oslab_mq_message>().read_unaligned() })
        })
    })?;
    if let Some(id) = waiter {wake_message(id);}
    Ok(())
}

pub fn receive_message(queue: u64, address: u64) -> Result<Option<u64>, i32>{
    TASKS.with(|s| {
        let t = s.running_mut();
        if crate::mq::receive(t.id, queue, &t.program.space, address)? {return Ok(Some(0));}
        t.message = Some((queue, address));  // 空队列时保留接收请求，等有消息再写回用户空间
        t.state = State::MessageWaiting;
        Ok(None)
    })
}

pub fn file(number: u64, args: [u64; 4]) -> Result<Option<u64>, i32>{
    TASKS.with(|s| crate::minifs::dispatch(&s.running().program.space, number, args).map(Some))  // 实验9，读写文件时按发起调用的任务页表检查文件名和数据地址
}

pub fn display(args: [u64; 5]) -> Result<Option<u64>, i32>{
    TASKS.with(|s| crate::graphics::submit(&s.running().program.space, args).map(Some))  // 实验12，提交画面时只读取当前任务有权访问的像素
}

pub fn input(args: [u64; 3]) -> Result<Option<u64>, i32>{
    TASKS.with(|s| crate::keyboard::read(&s.running().program.space, args[0], args[1], args[2]).map(Some))  // 键盘事件复制到当前任务的用户缓冲区，成功后才从输入队列取走
}

pub fn spawn(args: [u64; 5]) -> Result<Option<u64>, i32>{
    TASKS.with(|s| {
        let owner = s.running().id;
        let arguments = crate::spawn::arguments(&s.running().program.space, args[0], args[1], args[2], args[3])?;
        crate::mq::check_binding(owner, args[4])?;  // 实验10，先确认父任务有可用于接收退出通知的空队列
        if s.stdin != owner {return Err(-16);}
        if s.next > i64::MAX as u64 {return Err(-75);}
        let slot = s.items.iter().position(Option::is_none).ok_or(-12)?;
        let mut program = crate::minifs::load_program(&arguments[0])?;  // 参数表第一项是文件名，从当前 MiniFS 根目录取出 ELF
        if let Err(e) = crate::args::install(&mut program, &arguments) {program.release(); return Err(e);}
        let id = s.next;
        if let Err(e) = crate::mq::bind(owner, args[4], id, true) {program.release(); return Err(e);}  // 绑定通知失败要释放新程序，此时任务号和前台都还没变
        s.next += 1;
        s.items[slot] = Some(Task {
            id, program, state: State::Ready, continuation: None, message: None,
            parent: Some(owner), automatic: true, joining: false,
        });
        s.change_stdin(id);  // 子任务准备齐全后才接管键盘输入，失败时 shell 仍在前台
        s.push(slot);
        Ok(Some(id))
    })
}

pub fn next_event(now: u64) -> Option<u64>{
    TASKS.with(|s| s.items.iter().flatten().filter_map(|t| match t.state {
        State::Sleeping(deadline, _) => Some(if crate::sched::reached(now, deadline) {1} else {deadline.wrapping_sub(now)}),
        State::Reading(_, _) => Some(10000),
        State::MessageWaiting => Some(10000),
        _ => None,
    }).min().map(|delta| now.wrapping_add(delta)))
}

pub fn sleep(request: u64, remainder: u64) -> Result<Option<u64>, i32>{
    TASKS.with(|s| {
        let t = s.running_mut();
        let mut bytes = [0u8; 16];
        unsafe { t.program.space.copy(bytes.as_mut_ptr(), request, 16, false)? };
        if remainder != 0 {t.program.space.validate(remainder, 16, true)?;}
        let seconds = i64::from_le_bytes(bytes[..8].try_into().unwrap());
        let nanos = i64::from_le_bytes(bytes[8..].try_into().unwrap());
        let ticks = sleep_ticks(seconds, nanos)?;
        if ticks == 0 {
            if remainder != 0 {unsafe { t.program.space.copy([0u8; 16].as_ptr().cast_mut(), remainder, 16, true)? };}
            return Ok(Some(0));
        }
        let deadline = crate::trap::time().checked_add(ticks).ok_or(-75)?;
        t.state = State::Sleeping(deadline, remainder);  // 睡眠任务记下唤醒时刻，暂时不进就绪队列
        Ok(None)
    })
}

pub(crate) fn sleep_ticks(seconds: i64, nanos: i64) -> Result<u64, i32>{
    if seconds < 0 || !(0..1000000000).contains(&nanos) {return Err(-22);}
    (seconds as u64).checked_mul(crate::platform::TIMEBASE_FREQUENCY_HZ)
        .and_then(|n| n.checked_add((nanos as u64).div_ceil(100))).filter(|n| *n < 1u64 << 63).ok_or(-75)  // 每100纳秒一个计时单位，余数向上取整，避免提前醒来
}

pub fn read(fd: u64, address: u64, count: u64) -> Result<Option<u64>, i32>{
    TASKS.with(|s| {
        let owner = s.stdin;
        let t = s.running_mut();
        if fd != 0 || owner != t.id {return Err(-9);}  // 只允许当前前台任务读 fd 0，防止后台任务抢走输入
        if count == 0 {return Ok(Some(0));}
        t.program.space.validate(address, count, true)?;
        let byte = crate::uart::oslab_uart_try_get();
        if byte >= 0 {
            unsafe { t.program.space.copy([byte as u8].as_ptr().cast_mut(), address, 1, true)? };
            return Ok(Some(1));
        }
        t.state = State::Reading(address, count);  // 暂时没字节就挂起这次读，稍后由 poll 把结果写回
        Ok(None)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_task_set_stdin_owner(id: u64) -> i32{
    let _irq = pages::Irq::off();
    TASKS.with(|s| {
        if id != 0 && !s.live(id) {return -2;}
        s.change_stdin(id);
        0
    })
}

pub(crate) fn cancel_foreground(owner: u64, child: u64){
    TASKS.with(|s| {
        if let Some(i) = s.index(child) {
            let t = s.items[i].as_mut().unwrap();
            if t.parent == Some(owner) {
                t.parent = None;
                if s.live(owner) {s.change_stdin(owner);}  // 通知预约被取消时，仍存活的父任务可以重新接管输入
            }
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_task_bind_completion(owner: u64, queue: u64, child: u64) -> i32{
    let _irq = pages::Irq::off();
    TASKS.with(|s| {
        if owner == 0 || child == 0 || owner == child || !s.live(owner) || !s.live(child) {return -22;}
        crate::mq::bind(owner, queue, child, false).map_or_else(|e| e, |_| 0)
    })
}

pub fn practice(){
    let free = pages::free_count();
    unsafe {
        crate::teaching::run("hello").expect("hello ELF");
        crate::teaching::run("cat").expect("cat ELF without arguments");
    }
    assert_eq!(pages::free_count(), free);
    let mut space = ptr::null_mut();
    assert_eq!(unsafe { oslab_task_address_space(0, &mut space) }, -2);
    let _ = console::write_line(format_args!("[LAB5 practice] PASS hello=0 cat=2 free={}", free));
}

pub fn run(){
    let free = pages::free_count();
    unsafe { lab_api::oslab_judge_lab_5_testcase() };
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB5 ELF] completed free={}", free));
}

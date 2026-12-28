use core::{arch::global_asm, ffi::c_void, ptr, sync::atomic::{AtomicBool, Ordering}};
use crate::{console, lab_api, memory, pages, sbi, trap};

global_asm!(include_str!("user.S"));

#[repr(C, align(16))]
struct Stack([u8; 16384]);
//实验4具备地址空间后又补齐U态。
#[repr(C)]
struct Context {
    x: [u64; 32],
    status: u64,
    satp: u64,
}

const _: () = assert!(core::mem::size_of::<Context>() == 272);
const _: () = assert!(core::mem::offset_of!(Context, status) == 256);
const _: () = assert!(core::mem::offset_of!(Context, satp) == 264);
static mut STACK: Stack = Stack([0; 16384]);
static mut CONTEXT: Context = Context { x: [0; 32], status: 0, satp: 0 };
static ACTIVE: AtomicBool = AtomicBool::new(false);
const YIELDED: i64 = -4096;  // 内部标记让出 CPU，任务仍然活着，不能按退出回收

unsafe extern "C" {
    fn user_run(satp: u64, pc: u64, sp: u64, kernel_sp: u64, context: *mut Context, argv: u64, continuation: *const trap::Frame, argc: u64) -> i64;
    fn user_resume();
}

//保存内核上下文，切换页表，设置入口 sepc和栈
fn finish(frame: &mut trap::Frame, status: i64){
    let saved = unsafe { &*ptr::addr_of!(CONTEXT) };
    memory::switch(saved.satp);  // 换回进用户态之前的内核页表
    frame.x = saved.x;
    frame.x[10] = status as u64;
    frame.status = (saved.status & !0x122) | 0x100 | ((saved.status & 2) << 4);
    frame.pc = user_resume as *const () as u64;  // 让 sret 先回到汇编里的返回点，再交还给内核调用者
    frame.kernel_sp = 0;
}

pub fn handle(frame: &mut trap::Frame) -> bool{
    if !ACTIVE.load(Ordering::Relaxed) || frame.status & 0x100 != 0 {return false;}
    match frame.cause {
        8 if frame.x[17] == 124 && crate::task::current() => {  // 实验6，系统调用124表示用户主动让出 CPU
            frame.x[10] = 0;
            frame.pc += 4;  // 跳过这条四字节 ecall 再保存，下次就不会重复让出
            crate::task::suspend(frame);
            finish(frame, YIELDED);
        }
        8 if frame.x[17] == 93 => {
            let code = if crate::task::current() {frame.x[10] & 255} else {frame.x[10]};  // 任务退出只取低8位，例如291被收成35
            let status = i32::try_from(code).map(i64::from).unwrap_or(-22);
            finish(frame, status);
        }
        8 => {
            let result = match (crate::task::current(), frame.x[17]) {  // a7 存调用号，a0 开始依次存参数，结果再写回 a0
                (true, 63) => crate::task::read(frame.x[10], frame.x[11], frame.x[12]),  // 63 读标准输入，64 写标准输出或标准错误，101 使任务睡眠
                (true, 64) => crate::task::write(frame.x[10], frame.x[11], frame.x[12]).map(Some),
                (true, 101) => crate::task::sleep(frame.x[10], frame.x[11]),
                (true, 214) => Ok(Some(crate::task::brk(frame.x[10]))),  // 214 只调整当前任务所属地址空间的堆尾
                (true, n @ 1024..=1027) => crate::mq::dispatch(n, frame.x[10], frame.x[11]),  // 实验8，按调用号分到创建、发送、接收或删除队列
                (true, n @ 1028..=1031) => crate::task::file(n, [frame.x[10], frame.x[11], frame.x[12], frame.x[13]]),  // 实验9，1028到1031依次是创建、删除、读取和写入
                (true, 1032) => crate::task::spawn([frame.x[10], frame.x[11], frame.x[12], frame.x[13], frame.x[14]]),  // 实验10，父任务传入应用名和参数，请求启动子任务
                (true, 1033) => crate::task::display([frame.x[10], frame.x[11], frame.x[12], frame.x[13], frame.x[14]]),  // 实验12，1033 提交一帧画面，1034 读取键盘事件
                (true, 1034) => crate::task::input([frame.x[10], frame.x[11], frame.x[12]]),
                (true, n @ 1035..=1037) => crate::task::file(n, [frame.x[10], frame.x[11], frame.x[12], frame.x[13]]),  // 实验9选做，1035 遍历目录，1036 查文件信息，1037 改名
                _ => Err(-38),  // 实验3，未知调用返回 -38，用户程序仍能接着执行
            };

            //处理ecall 后前进4字节，异步时钟不跳过原指令
            frame.pc += 4;
            match result {
                Ok(None) => {  // 等待输入或消息时先保存现场，真正的返回值等唤醒时填入
                    frame.x[10] = 0;
                    crate::task::suspend(frame);
                    finish(frame, YIELDED);
                }
                Ok(Some(value)) => frame.x[10] = value,
                Err(e) => frame.x[10] = e as i64 as u64,
            }
        }
        cause if cause == (1u64 << 63) | 5 => {
            if crate::task::current() && crate::sched::active() {
                crate::sched::tick();
                crate::task::suspend(frame);  // 时钟可以打断任意指令，保留原 pc 才不会漏执行
                finish(frame, YIELDED);
            } else {assert_eq!(sbi::oslab_sbi_time_set_timer(u64::MAX).error, 0);}
        }
        cause if cause >> 63 == 0 => {
            let _ = console::write_line(format_args!(
                "[USER fault] cause={} pc={:#x} value={:#x}", cause, frame.pc, frame.value
            ));
            finish(frame, -14);  // 用户访问无效地址时终止这次运行，内核仍可处理后续任务
        }
        _ => return false,
    }
    if frame.status & 0x100 == 0 && crate::task::current() && crate::sched::expired() {  // 系统调用期间时间片也可能用完，回用户态前再查一次
        crate::task::suspend(frame);
        finish(frame, YIELDED);
    }
    true
}

//退出或故障时切回内核
unsafe fn execute(handle: *mut c_void, entry: u64, sp: u64, out: *mut lab_api::OslabUserResult, is_task: bool) -> i32{
    if handle.is_null() || (handle as usize) % core::mem::align_of::<memory::Space>() != 0
        || out.is_null() || (out as usize) % 8 != 0
        || !(memory::USER_START..memory::USER_END).contains(&entry) || entry % 2 != 0
        || !(memory::USER_START..=memory::USER_END).contains(&sp) || sp % 16 != 0 {
        return -22;
    }
    if ACTIVE.swap(true, Ordering::Acquire) {return -16;}
    let saved = trap::save();
    let value = unsafe { (*handle.cast::<memory::Space>()).value() };
    let top = ptr::addr_of_mut!(STACK) as u64 + core::mem::size_of::<Stack>() as u64;  // 陷阱用独立的内核栈，用户栈指针无效时也能接管
    trap::install();
    let clock = if is_task {Some(crate::sched::Clock::start())} else {None};
    let argv = if is_task {sp + 8} else {0};
    let continuation = if is_task {crate::task::continuation()} else {None};  // 首次运行没有保存的现场，以后从上次中断或让出的位置继续
    let frame = continuation.as_ref().map_or(ptr::null(), |f| f as *const trap::Frame);
    let argc = if is_task {crate::task::argc()} else {0};
    let status = unsafe { user_run(value, entry, sp, top, ptr::addr_of_mut!(CONTEXT), argv, frame, argc) };
    drop(clock);
    let reason = if status == YIELDED && is_task {3} else if status >= 0 {1} else {2};  // 原因1表示主动退出，2表示异常，3表示暂时交回 CPU
    unsafe { out.write(lab_api::OslabUserResult { status, reason }) };
    ACTIVE.store(false, Ordering::Release);
    trap::restore(saved);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_execute(handle: *mut c_void, entry: u64, sp: u64, out: *mut lab_api::OslabUserResult) -> i32{
    unsafe { execute(handle, entry, sp, out, false) }
}

pub(crate) unsafe fn execute_task(handle: *mut c_void, entry: u64, sp: u64, out: *mut lab_api::OslabUserResult) -> i32{
    unsafe { execute(handle, entry, sp, out, true) }
}

pub fn run(){
    let count = pages::free_count();
    unsafe { lab_api::oslab_judge_lab_3_testcase() };
    assert_eq!(pages::free_count(), count);
    let _ = console::write_line(format_args!("[LAB3 user] completed free={}", count));
}

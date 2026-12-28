use core::{arch::asm, sync::atomic::{AtomicBool, AtomicU64, Ordering}};
use crate::{console, sbi, task, trap};

const QUANTUM: u64 = 10000;  // 实验7，平台每秒计时一千万次，一个时间片约为1毫秒
static PREEMPT: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static EXPIRED: AtomicBool = AtomicBool::new(false);
static LIMIT: AtomicU64 = AtomicU64::new(0);
static TICKS: AtomicU64 = AtomicU64::new(0);

pub fn reached(now: u64, deadline: u64) -> bool{ now.wrapping_sub(deadline) < (1u64 << 63) }
pub fn active() -> bool{ ACTIVE.load(Ordering::Relaxed) }
pub fn expired() -> bool{ active() && (EXPIRED.load(Ordering::Relaxed) || reached(trap::time(), LIMIT.load(Ordering::Relaxed))) }
fn timer(deadline: u64){ assert_eq!(sbi::oslab_sbi_time_set_timer(deadline).error, 0); }

pub struct Clock {
    counter: u64,
    armed: bool,
}

impl Clock {
    pub fn start() -> Self{
        let counter;
        unsafe { asm!("csrr {}, scounteren", out(reg) counter); asm!("csrs scounteren, {}", in(reg) 2u64); }
        let now = trap::time();
        let quantum = PREEMPT.load(Ordering::Relaxed).then(|| now.checked_add(QUANTUM).expect("quantum deadline"));  // 开启抢占才给当前任务限定时间片，主动让出也能提前结束本轮
        let event = task::next_event(now);
        let deadline = match (quantum, event) {
            (Some(a), Some(b)) => Some(if a.wrapping_sub(now) < b.wrapping_sub(now) {a} else {b}),  // 睡眠到期或需要检查输入时，不必等当前任务用完整个时间片
            (a, b) => a.or(b),
        };
        let armed = deadline.is_some();
        if let Some(deadline) = deadline {
            EXPIRED.store(false, Ordering::Relaxed);
            LIMIT.store(deadline, Ordering::Relaxed);
            ACTIVE.store(true, Ordering::Relaxed);
            timer(deadline);  // 把最早的截止时刻交给固件，到点触发时钟中断
            unsafe { asm!("csrs sie, {}", in(reg) 32u64) };
        }
        Self { counter, armed }
    }
}

pub fn idle(){
    let saved = trap::save();
    trap::install();
    let deadline = task::next_event(trap::time()).expect("idle waiting event");
    EXPIRED.store(false, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    LIMIT.store(deadline, Ordering::Relaxed);
    timer(deadline);
    unsafe { asm!("csrs sie, {}", in(reg) 32u64) };
    while !EXPIRED.load(Ordering::Relaxed) {
        unsafe { asm!("wfi", "csrsi sstatus, 2", "csrci sstatus, 2") };  // 没有就绪任务时等中断，醒来后再检查等待条件
    }
    timer(u64::MAX);
    ACTIVE.store(false, Ordering::Relaxed);
    EXPIRED.store(false, Ordering::Relaxed);
    trap::restore(saved);
}

pub fn cooperative(){
    let free = crate::pages::free_count();
    unsafe { crate::teaching::run("yield").expect("cooperative tasks") };
    assert_eq!(crate::pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB7 cooperative] PASS free={}", free));
}

impl Drop for Clock {
    fn drop(&mut self){
        if self.armed {
            timer(u64::MAX);  // 本轮结束撤销旧时钟，避免它打断下一轮
            ACTIVE.store(false, Ordering::Relaxed);
            EXPIRED.store(false, Ordering::Relaxed);
        }
        unsafe { asm!("csrw scounteren, {}", in(reg) self.counter) };
    }
}

pub fn tick(){
    timer(u64::MAX);
    EXPIRED.store(true, Ordering::Relaxed);  // 在内核处理系统调用时到期也先记下来，返回用户态前检查
    TICKS.fetch_add(1, Ordering::Relaxed);
}

pub fn kernel_timer(frame: &trap::Frame) -> bool{
    if active() && frame.status & 0x100 != 0 && frame.cause == (1u64 << 63) | 5 {tick(); true} else {false}
}

pub fn enable(){ PREEMPT.store(true, Ordering::Relaxed); }
pub(crate) fn preemption(enabled: bool) -> bool{ PREEMPT.swap(enabled, Ordering::Relaxed) }

pub fn run(){
    enable();  // 先前的协作示例靠主动让出，从这里开始允许时钟抢占
    let before = TICKS.load(Ordering::Relaxed);
    unsafe {
        crate::teaching::run("timer").expect("timer practice");
        crate::teaching::run("sleep").expect("sleep practice");
        crate::lab_api::oslab_judge_lab_7_testcase();
    }
    let count = TICKS.load(Ordering::Relaxed) - before;
    assert!(count > 0);
    assert!(!task::current());
    let _ = console::write_line(format_args!("[LAB7 scheduler] completed timer_interrupts={}", count));
}

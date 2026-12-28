use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU64, Ordering};
use crate::{console, platform, runtime, sbi};

global_asm!(include_str!("trap.S"));
global_asm!(include_str!("trap_probe.S"));

#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Frame {
    pub(crate) x: [u64; 32],
    pub(crate) status: u64,
    pub(crate) pc: u64,  // sepc 决定恢复时从哪条指令继续
    pub(crate) cause: u64,
    pub(crate) value: u64,  // stval 在缺页时可用来定位出错的虚拟地址
    pub(crate) kernel_sp: u64,
}
/*
入口用sscratch区分来自用户还是内核，必要时换到内核栈
把寄存器和状态存成304字节的现场，汇编偏移与Rust结构逐项对应。返回前还原并执行sret
*/
const _: () = assert!(core::mem::size_of::<Frame>() == 304);
const _: () = assert!(core::mem::offset_of!(Frame, status) == 256);
const _: () = assert!(core::mem::offset_of!(Frame, pc) == 264);
const _: () = assert!(core::mem::offset_of!(Frame, cause) == 272);
const _: () = assert!(core::mem::offset_of!(Frame, value) == 280);
const _: () = assert!(core::mem::offset_of!(Frame, kernel_sp) == 288);

unsafe extern "C" {
    fn trap_entry();
    fn trap_probe(out: *mut u64);
    static trap_probe_begin: u8;
    static trap_probe_end: u8;
}

#[derive(Clone, Copy)]
struct Sample {
    cause: u64,
    pc: u64,
    status: u64,
    time: u64,
    sp: u64,
}

const EMPTY: Sample = Sample { cause: 0, pc: 0, status: 0, time: 0, sp: 0 };
static TICKS: AtomicU64 = AtomicU64::new(0);
static ERROR: AtomicU64 = AtomicU64::new(0);
static SAMPLES: runtime::KernelCell<[Sample; 3]> = runtime::KernelCell::new([EMPTY; 3]);

pub fn time() -> u64{ let value; unsafe { asm!("rdtime {}", out(reg) value, options(nomem, nostack)) }; value }
//scause` 指明原因，最高位为1、低位5表示S态时钟中断
#[unsafe(no_mangle)]
pub extern "C" fn trap_dispatch(frame: &mut Frame){
    if crate::sched::kernel_timer(frame) {return;}  // 调度时钟和用户陷阱各有处理入口，剩下的才交给本实验计数
    if crate::user::handle(frame) {return;}
    if frame.cause != (1u64 << 63) | 5 || frame.status & 0x100 == 0 {
        let _ = console::write_line(format_args!(
            "[LAB3 trap] unexpected cause={:#x} pc={:#x} value={:#x}", frame.cause, frame.pc, frame.value
        ));
        let _ = sbi::oslab_sbi_time_set_timer(u64::MAX);
        console::flush();
        let _ = sbi::oslab_sbi_system_reset(0, 1);
        runtime::oslab_kernel_panic();
    }
    let tick = TICKS.load(Ordering::Relaxed);
    let now = time();
    if tick < 3 {
        SAMPLES.with(|samples| samples[tick as usize] = Sample {  // 保存每次中断的原因、位置和时刻，结束后再核对间隔
            cause: frame.cause, pc: frame.pc, status: frame.status, time: now, sp: frame.x[2],
        });
    } else {
        ERROR.store(1, Ordering::Relaxed);
    }
    if frame.x[0] != 0 || frame.x[2] != frame as *const Frame as u64 + 304
        || frame.x[2] % 16 != 0 || frame.status & 0x22 != 0x20 {
        ERROR.store(2, Ordering::Relaxed);
    }
    let next = if tick < 2 { now.checked_add(10000).unwrap_or(u64::MAX) } else { u64::MAX };  // tick 从0开始，前两次续约，第三次用最大值撤销定时
    if sbi::oslab_sbi_time_set_timer(next).error != 0 {
        ERROR.store(3, Ordering::Relaxed);
        frame.status &= !0x20;
    }
    TICKS.store(tick + 1, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Saved {
    status: u64,
    enables: u64,
    vector: u64,
    scratch: u64,
    pc: u64,
    cause: u64,
    value: u64,
}

pub(crate) fn save() -> Saved{
    let status;
    let enables;
    let vector;
    let scratch;
    let pc;
    let cause;
    let value;
    unsafe {
        asm!("csrrci {}, sstatus, 2", out(reg) status);  // 一条指令读出原状态并关中断，避免保存到一半又被打断
        asm!("csrr {}, sie", out(reg) enables);
        asm!("csrr {}, stvec", out(reg) vector);
        asm!("csrr {}, sscratch", out(reg) scratch);
        asm!("csrr {}, sepc", out(reg) pc);
        asm!("csrr {}, scause", out(reg) cause);
        asm!("csrr {}, stval", out(reg) value);
    }
    Saved { status, enables, vector, scratch, pc, cause, value }
}

pub(crate) fn restore(saved: Saved){
    unsafe {
        asm!("csrw sie, {}", in(reg) saved.enables);
        asm!("csrw stvec, {}", in(reg) saved.vector);
        asm!("csrw sscratch, {}", in(reg) saved.scratch);
        asm!("csrw sepc, {}", in(reg) saved.pc);
        asm!("csrw scause, {}", in(reg) saved.cause);
        asm!("csrw stval, {}", in(reg) saved.value);
        asm!("csrw sstatus, {}", in(reg) saved.status);  // 最后才还原总开关，避免入口和栈还没恢复就收到中断
    }
}

pub(crate) fn install(){
    unsafe { asm!("csrw stvec, {}", "csrw sscratch, zero", in(reg) trap_entry as *const () as u64) };
}

fn timer_round(round: u64, probe: bool, delivery: bool){
    let saved = save();
    TICKS.store(0, Ordering::Relaxed);
    ERROR.store(0, Ordering::Relaxed);
    SAMPLES.with(|samples| *samples = [EMPTY; 3]);
    let entry = trap_entry as *const () as u64;
    assert_eq!(entry % 4, 0);
    unsafe { asm!("csrw stvec, {}", in(reg) entry) };
    let _ = console::write_line(format_args!("[LAB3 timer] round={} before: ticks=0", round));
    console::flush();
    let start = time();
    let mut registers = [0u64; 37];
    let set = sbi::oslab_sbi_time_set_timer(start.checked_add(10000).expect("timer deadline"));
    if set.error == 0 {
        unsafe { asm!("csrw sie, {}", "csrsi sstatus, 2", in(reg) if delivery { 32u64 } else { 0u64 }) };  // 超时测试故意不开放时钟中断，所以预期 ticks 为0
        if probe {unsafe { trap_probe(registers.as_mut_ptr()) };}
        while TICKS.load(Ordering::Relaxed) < 3 && time().wrapping_sub(start) < platform::TIMEBASE_FREQUENCY_HZ {
            core::hint::spin_loop();
        }
        let quiet = time();
        while time().wrapping_sub(quiet) < 30000 {core::hint::spin_loop();}  // 再等三个间隔，确认撤销后没有第四次中断
    }
    unsafe { asm!("csrci sstatus, 2") };
    let cancel = sbi::oslab_sbi_time_set_timer(u64::MAX);
    let pending: u64;
    unsafe { asm!("csrr {}, sip", out(reg) pending) };
    let ticks = TICKS.load(Ordering::Relaxed);
    let error = ERROR.load(Ordering::Relaxed);
    let samples = SAMPLES.with(|samples| *samples);
    if cancel.error != 0 {
        panic!("timer cancel error={} interrupts remain disabled", cancel.error);
    }
    restore(saved);
    let after = save();
    restore(after);
    assert_eq!(after, saved);  // 对照整组控制寄存器，进入前开着或关着中断都要恢复原状
    assert_eq!((set.error, cancel.error), (0, 0));
    assert_eq!((ticks, error, pending & 32), (if delivery { 3 } else { 0 }, 0, 0));
    if !delivery {
        assert!(time().wrapping_sub(start) >= platform::TIMEBASE_FREQUENCY_HZ);
        let _ = console::write_line(format_args!("[LAB3 timeout] PASS ticks=0 recovered=true restored=true"));
        return;
    }
    if probe {
        for (n, &value) in registers[..32].iter().enumerate() {
            let expected = match n {
                0 | 5 => 0,
                2 => registers[32],
                3 => registers[33],
                4 => registers[34],
                _ => 4096 + n as u64,
            };
            assert_eq!(value, expected, "register x{} changed", n);
        }
        assert_eq!(registers[35], 0x12345678);
        assert_eq!(registers[36], 0x23456789);
        let begin = core::ptr::addr_of!(trap_probe_begin) as u64;
        let end = core::ptr::addr_of!(trap_probe_end) as u64;
        assert!(samples.iter().any(|sample| (begin..end).contains(&sample.pc)));  // 至少一次中断真的落在寄存器测试循环里，防止没被打断也通过
        let _ = console::write_line(format_args!("[LAB3 registers] PASS gpr=31 stack_guards=2 timer_in_probe=true"));
    }
    for (index, sample) in samples.iter().enumerate() {
        assert!(sample.time >= start + 10000);
        if index > 0 {assert!(sample.time >= samples[index - 1].time + 10000);}
        let _ = console::write_line(format_args!(
            "[LAB3 timer] round={} tick={} cause={:#x} spp={} sp={:#x} pc={:#x} elapsed={}",
            round, index + 1, sample.cause, (sample.status >> 8) & 1, sample.sp,
            sample.pc, sample.time - start
        ));
    }
    let _ = console::write_line(format_args!(
        "[LAB3 timer] round={} after: ticks={} pending=0 restored=true quiet=true entry_sie={}",
        round, ticks, (saved.status >> 1) & 1
    ));
}
//实践中前两次续约10000个时钟单位，第三次撤销。进入测试前保存控制寄存器，正常或超时都恢复。
pub fn run(){
    timer_round(1, false, true);
    let caller = save();
    unsafe { asm!("csrw sie, zero", "csrsi sstatus, 2") };
    timer_round(2, false, true);
    unsafe { asm!("csrci sstatus, 2") };
    restore(caller);
    timer_round(3, true, true);
    timer_round(4, false, false);
    let _ = console::write_line(format_args!("[LAB3 timer] PASS"));
}

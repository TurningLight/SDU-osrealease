#![no_std]
#![allow(dead_code)]
extern crate alloc;
pub use oslab_abi as abi;
pub use oslab_kernel_heap as heap;
pub use oslab_runtime as runtime;
pub use oslab_sbi as sbi;
#[path="../config/platform.rs"] pub mod platform;
#[path="../lib/lab_api.rs"] pub mod lab_api;
#[path="../lib/virtio/kernel_hal.rs"] mod graphics_hal;
oslab_virtio_gpu::kernel_session!(gpu_session, crate::graphics_hal::KernelHal);  // 桌面和课程版使用同一个 GPU 库
#[path="../../rust-kernel/src/trap.rs"] mod trap;
#[path="../../rust-kernel/src/pages.rs"] mod pages;
#[path="../../rust-kernel/src/memory.rs"] mod memory;
#[path="../../rust-kernel/src/teaching_pages.rs"] mod teaching_pages;
#[path="../../rust-kernel/src/teaching.rs"] mod teaching;
#[path="../../rust-kernel/src/user.rs"] mod user;
#[path="../../rust-kernel/src/elf.rs"] mod elf;
#[path="../../rust-kernel/src/args.rs"] mod args;
#[path="../../rust-kernel/src/spawn.rs"] mod spawn;
#[path="../../rust-kernel/src/dma.rs"] mod dma;
#[path="../../rust-kernel/src/devices.rs"] mod devices;
#[path="../../rust-kernel/src/brk.rs"] mod brk;
#[path="../../rust-kernel/src/uart.rs"] mod serial;
mod keyboard;
mod disk;
mod minifs;
mod screen;
mod desktop;
mod editor;
mod terminal;
mod console {
    pub use oslab_console::*;
    pub fn put(b: u8){ crate::terminal::write(b); }  // 用户程序写出的字节进终端窗口
}
mod uart {
    pub fn oslab_uart_try_get() -> i32{ crate::terminal::read() }  // 从窗口的输入队列读键，队列空时返回 -1
}
mod graphics {
    use core::sync::atomic::{AtomicBool, Ordering};
    pub static FULL: AtomicBool = AtomicBool::new(false);  // FULL 开启时把画面和按键交给游戏
    pub fn submit(space: &crate::memory::Space, args: [u64; 5]) -> Result<u64, i32>{
        let [at,n,w,h,format]=args;
        if format!=1 || !(1..=1280).contains(&w) || !(1..=720).contains(&h) || w*h*4!=n {return Err(-22);}
        space.validate(at,n,false)?;
        crate::gpu_session::with_display(|gpu| {
            let frame=gpu.prepare_frame(w as u32,h as u32).map_err(|_|5i64)?;
            unsafe {space.copy(frame.as_mut_ptr(),at,n,false)}.map_err(|e| -(e as i64))?;
            gpu.present_frame().map_err(|_|5i64)?;
            Ok(())
        }).map_err(|e| -(e as i32))?;
        FULL.store(true, Ordering::Relaxed);  // 第一帧提交成功后再把画面交给游戏
        Ok(0)
    }
}
mod task {
    include!("../../rust-kernel/src/task.rs");  // 复用课程版的任务管理，下面另加桌面用的功能
    pub fn step() -> bool{
        let ready = TASKS.with(|s| {s.poll(); s.length > 0});  // 先查有无任务可以运行，等输入时仍能回到桌面
        if ready {assert_eq!(oslab_task_run_once(), 0);}
        ready
    }
    pub fn count() -> usize{ TASKS.with(|s| s.items.iter().flatten().count()) }
}
mod mq {
    include!("../../rust-kernel/src/mq.rs");
    pub fn count() -> usize{ QUEUES.with(|q| q.iter().filter(|a| a.owner.is_some()).count()) }  // 监视器只记正在使用的消息队列
}
mod sched {
    include!("../../rust-kernel/src/sched.rs");
    pub fn ticks() -> u64{ TICKS.load(Ordering::Relaxed) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> !{
    let _ = console::write_line(format_args!("Kernel panic: {}", info));
    console::flush();
    runtime::oslab_kernel_panic()
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_main() -> !{
    assert_eq!(unsafe { teaching_pages::map_pool() }, 0);  // 先映射物理页，再开任务调度
    sched::enable();
    let free = pages::free_count();
    devices::init();
    keyboard::start().expect("keyboard");
    let mut mouse = keyboard::Mouse::start();  // 键盘已开启，再从 VirtIO tablet 读取 X 和 Y
    assert_eq!(gpu_session::oslab_display_start(), 0);
    minifs::course_mount();
    unsafe { teaching::run("install-play").unwrap(); teaching::run("files").unwrap(); }
    let mut disk=disk::Disk::open().expect("Luma disk unavailable or damaged, original data kept");  // 先恢复磁盘中的文件，再进入桌面
    desktop::run(&mut mouse,&mut disk);  // 从这里开始读按键、移动窗口、更新画面
    drop(disk);
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    assert_eq!(gpu_session::oslab_display_stop(), 0);
    drop(mouse);
    keyboard::stop().unwrap();
    assert!(dma::clean() && mq::clean());  // 关机前确认无 DMA 和消息队列留在内存中
    assert_eq!(task::count(), 0);
    assert_eq!(task::stdin_owner(), 0);
    assert_eq!(pages::free_count(), free);  // 退出桌面后可用页数应恢复到启动时的页数
    let _ = console::write_line(format_args!("[Luma] shutdown free={} dma=0 tasks=0 queues=0", free));
    console::flush();
    let _ = sbi::oslab_sbi_system_reset(0, 0);
    runtime::oslab_unimplemented()
}

#![no_std]

extern crate alloc;

pub use oslab_abi as abi;
pub use oslab_console as console;
pub use oslab_kernel_heap as heap;
pub use oslab_runtime as runtime;
pub use oslab_sbi as sbi;

#[path = "../config/platform.rs"]
pub mod platform;
#[path = "../lib/lab_api.rs"]
pub mod lab_api;

mod uart;
mod foundations;
mod trap;
mod pages;
mod teaching_pages;
mod memory;
mod user;
mod elf;
mod task;
mod args;
mod sched;
mod mq;
mod minifs;
mod spawn;
mod integration;
mod dma;
mod graphics;
mod devices;
mod keyboard;
#[path = "../lib/virtio/kernel_hal.rs"]
mod graphics_hal;
oslab_virtio_gpu::kernel_session!(gpu_session, crate::graphics_hal::KernelHal);  // 实验12，显卡和内核通过这里共用一套 DMA 分配接口
mod brk;
mod teaching;
#[path = "../tests/lab4_contract.rs"]
mod memory_checks;
#[path = "../tests/lab5_contract.rs"]
mod elf_checks;
#[path = "../tests/lab6_brk.rs"]
mod brk_checks;
#[path = "../tests/lab6_yield.rs"]
mod yield_checks;
#[path = "../tests/lab7_contract.rs"]
mod scheduler_checks;
#[path = "../tests/lab8_contract.rs"]
mod queue_checks;
#[path = "../tests/lab9_contract.rs"]
mod filesystem_checks;
#[path = "../tests/lab10_contract.rs"]
mod spawn_checks;
#[path = "../tests/lab12_contract.rs"]
mod graphics_checks;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> !{
    let _ = console::write_line(format_args!("Kernel panic: {}", info));
    console::flush();
    runtime::oslab_kernel_panic()
}

fn uart_demo(){
    let _ = console::write_line(format_args!("Echo: send 3 bytes"));
    console::flush();
    let mut zz = 0;
    while zz < 3 {  // 实验1，按字节计数，一个汉字可能占满这三个字节
        if let Some(byte) = console::try_get() {
            console::put(byte);  // 收到什么就原样发回，零字节也算一个
            zz += 1;
        } else {
            core::hint::spin_loop();
        }
    }
    let _ = console::write_line(format_args!("\nLine: enter text, then press Enter"));
    console::flush();
    let mut nico = [0u8; 64];  // 最后一个字节留给行尾的零，最多放63字节正文
    let Ok(mut line) = console::LineReader::new(&mut nico) else { return; };
    loop {
        match line.poll() {  // 只处理当前收到的内容，没收完就接着轮询
            console::LineResult::Ready => {
                let _ = console::write_fmt(format_args!("Line: "));
                for &byte in line.line() {console::put(byte);}
                console::put(b'\n');
                break;
            }
            console::LineResult::Overflow => {
                let _ = console::write_line(format_args!("Line too long (max 63 bytes)"));
                break;
            }
            console::LineResult::Nul => {
                let _ = console::write_line(format_args!("NUL ignored"));
            }
            console::LineResult::Pending => core::hint::spin_loop(),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_main() -> !{  // 实验0，启动汇编完成分页、栈和堆的准备后进入这里
    /*
    接入三字节回显和64字节缓冲区,留1字节作结束标记，最多收63字节
    */
    let _ = console::write_line(format_args!("Hello,World! 来自我们的 Rust 内核"));
    console::flush();
    if matches!(option_env!("OSLAB_LAB1_DEMO"), Some("1")) {  // 编译时决定走串口演示、交互图形、图形自测还是完整验收
        uart_demo();
    } else if matches!(option_env!("OSLAB_GRAPHICS_DEMO"), Some("1")) {
        assert_eq!(unsafe { teaching_pages::map_pool() }, 0);
        sched::enable();
        graphics::demo();  // 进入可输入命令的图形 shell，等用户启动应用
    } else if matches!(option_env!("OSLAB_GRAPHICS_ONLY"), Some("1")) {
        assert_eq!(unsafe { teaching_pages::map_pool() }, 0);
        sched::enable();
        graphics::run();  // 只跑图形测试，结束后走下面的关机流程
    } else {
        unsafe { lab_api::oslab_judge_lab_1_testcase() };  // 实验1，默认走自动用例，人工回显示例在上面的 uart_demo 分支
        foundations::run();  // 实验2，从外部调用一路检查到堆、平台、课程输入和固件接口
        trap::run();  // 实验3先测内核时钟，等页池准备好再测用户陷阱
        pages::run();
        user::run();  // 用户程序要有独立地址空间，所以上一步先检查物理页
        memory::run();  // 实验4，核对同一虚拟地址在不同页表下是否访问各自的数据
        memory_checks::run();
        task::practice();  // 实验5，实际装入 hello 和不带文件名的 cat
        task::run();
        elf_checks::run();
        brk::practice();
        brk_checks::run();
        brk::pause();  // 实验6，在用户程序让出 CPU 后检查堆里的值
        brk::run();  // 实验6，检查内存不足时旧堆尾和原来的数据能否保留
        yield_checks::run();
        sched::cooperative();  // 实验7，先看任务主动交替执行，再开启时钟抢占
        sched::run();
        unsafe { lab_api::oslab_judge_lab_4_group_sv39_abi_testcase() };  // 实验4的两个输入用例要等实验7实现阻塞读才能跑
        scheduler_checks::run();
        mq::run();  // 实验8，队列传消息时使用上一阶段的阻塞和唤醒机制
        queue_checks::run();
        minifs::run();  // 实验9，在内存镜像里建文件，换一个程序读取并改名
        filesystem_checks::run();
        spawn::run();  // 实验10，按文件名启动子任务，退出后由父任务接收通知
        spawn_checks::run();
        integration::run();  // 实验11，连续启动应用并逐组检查资源回收
        spawn::shell();  // 调用真实 shell，是否自动输入命令由 spawn.rs 的编译选项决定
        graphics::run();  // 实验12，联合验收最后运行图形测试和限定帧数的游戏
    }
    let _ = console::write_line(format_args!("UART done"));
    console::flush();  //在全程结束后排空串口并请求关机
    let _ = sbi::oslab_sbi_system_reset(0, 0);  // 两个参数都为0，向固件请求正常关机
    runtime::oslab_unimplemented()
}

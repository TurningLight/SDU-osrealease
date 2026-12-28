use core::ptr;
use crate::{console, dma, memory::Space, pages, task};

fn error(e: oslab_virtio_gpu::Error) -> i64{
    match e {
        oslab_virtio_gpu::Error::OutOfMemory => 12,
        oslab_virtio_gpu::Error::InvalidGeometry => 22,
        _ => 5,
    }
}

pub fn submit(space: &Space, args: [u64; 5]) -> Result<u64, i32>{
    let _irq = pages::Irq::off();
    let [address, bytes, width, height, format] = args;  // 系统调用1033传入用户画面地址、字节数、宽、高和像素格式
    if !(1..=1280).contains(&width) || !(1..=720).contains(&height) || format != 1 || bytes != width * height * 4 {return Err(-22);}  // 格式1按蓝、绿、红、透明度排列，每个像素正好占4字节
    if crate::devices::oslab_gpu_mmio().is_null() {return Err(-19);}
    space.validate(address, bytes, false)?;  // 先检查整帧所有页都可读，避免只取到一部分画面
    crate::gpu_session::with_display(|gpu| {
        let frame = gpu.prepare_frame(width as u32, height as u32).map_err(error)?;  // 让驱动准备本帧缓冲区，用户程序无需接触设备寄存器
        unsafe { space.copy(frame.as_mut_ptr(), address, bytes, false) }.map_err(|e| -(e as i64))?;  // 把用户图像复制进驱动缓冲，跨页时重新查当前任务的页表
        gpu.present_frame().map_err(error)?;  // 交给 GPU 库按设备行跨度整理像素、传输并刷新显示区域
        Ok(0)
    }).map_err(|e| -(e as i32))
}

pub fn run(){
    let free = pages::free_count();
    crate::devices::init();
    assert!(!crate::devices::oslab_gpu_mmio().is_null());
    unsafe {
        crate::lab_api::oslab_judge_lab_12_group_dma_testcase();
        crate::lab_api::oslab_judge_lab_12_group_frame_boundaries_testcase();  // 先试错误尺寸等边界条件，再用纯色、棋盘格和边框检查图像
        crate::lab_api::oslab_judge_lab_12_case_graphics_frame_solid_copy_testcase();
        crate::lab_api::oslab_judge_lab_12_case_graphics_frame_checkerboard_testcase();
        crate::lab_api::oslab_judge_lab_12_case_graphics_frame_minimum_testcase();
        crate::lab_api::oslab_judge_lab_12_case_graphics_frame_maximum_border_testcase();
    }
    assert_eq!(pages::free_count(), free);
    assert!(dma::clean());
    let _ = console::write_line(format_args!("[LAB12 display] completed free={}", free));
    crate::keyboard::start().expect("start Virtio keyboard");  // 键盘和 mGBA 用例需要输入设备，在显示测试完成后再打开
    unsafe {
        crate::lab_api::oslab_judge_lab_12_case_graphics_input_empty_testcase();
        crate::lab_api::oslab_judge_lab_12_case_graphics_input_keyboard_a_press_release_testcase();
        crate::lab_api::oslab_judge_lab_12_case_graphics_input_overflow_recover_testcase();
        crate::lab_api::oslab_judge_lab_12_group_mgba_testcase();
    }
    crate::keyboard::stop().expect("stop Virtio keyboard");
    assert!(dma::clean());  // 停止设备后既要查空闲页数，也要确认没有遗留的 DMA 租约
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB12 input] completed free={}", free));
    crate::graphics_checks::run();
    course_game();
}

fn course_game(){
    let free = pages::free_count();
    crate::keyboard::start().expect("restart Virtio keyboard");
    assert_eq!(crate::gpu_session::oslab_display_start(), 0);
    crate::minifs::course_mount();
    let mut file = ptr::null();
    let mut length = 0;
    assert_eq!(unsafe { crate::minifs::oslab_minifs_lookup(b"mgba".as_ptr(), 4, &mut file, &mut length) }, 0);
    let args = [b"mgba".as_slice(), b"pokemon.gba", b"--frames", b"50"].map(|bytes| crate::lab_api::OslabArgument { bytes: bytes.as_ptr(), length: bytes.len() as u64 });  // 自动演示限制为50帧，跑完后内核可以继续检查资源
    let mut id = 0;
    assert_eq!(unsafe { task::oslab_task_create_args(file, length, 4, args.as_ptr(), &mut id) }, 0);
    assert_eq!(task::oslab_task_set_stdin_owner(id), 0);
    let _ = console::write_line(format_args!("[LAB12 game] begin"));
    assert_eq!(task::oslab_task_run(), 0);
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, 0);  // 等模拟器返回，再依次关闭显示、键盘并卸载文件系统
    assert_eq!((status, reason), (0, 1));
    assert_eq!(crate::gpu_session::oslab_display_stop(), 0);
    crate::keyboard::stop().expect("stop game keyboard");
    assert_eq!(crate::minifs::oslab_minifs_unmount(), 0);
    assert!(dma::clean());
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB12 game] PASS frames=50 status=0 free={}", free));
}

pub fn demo(){
    let free = pages::free_count();
    crate::devices::init();
    crate::keyboard::start().expect("start demo keyboard");
    assert_eq!(crate::gpu_session::oslab_display_start(), 0);
    crate::minifs::course_mount();
    unsafe { crate::teaching::run("install-play").expect("install play") };  // 把 play 安装到这次开机的内存文件系统，后面的 shell 才能按名启动
    assert_eq!(crate::minifs::oslab_minifs_unmount(), 0);
    crate::spawn::shell_session(None, "LAB12");  // 交互演示不注入脚本，等用户在 shell 里输入命令
    assert_eq!(crate::gpu_session::oslab_display_stop(), 0);
    crate::keyboard::stop().expect("stop demo keyboard");
    assert!(dma::clean());
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB12 demo] completed free={}", free));
}

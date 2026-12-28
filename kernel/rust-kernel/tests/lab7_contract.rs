use alloc::vec::Vec;
use core::{arch::{asm, global_asm}, ffi::c_void, ptr};
use crate::{console, lab_api::OslabArgument, memory, pages, task};

global_asm!(include_str!("lab7_probe.S"));

unsafe extern "C" {
    static lab7_exit_start: u8;
    static lab7_exit_end: u8;
    static lab7_read_start: u8;
    static lab7_read_end: u8;
    fn oslab_judge_input_uart(bytes: *const u8, length: u64);
}

fn image(start: *const u8, end: *const u8) -> Vec<u8>{
    crate::elf_checks::image_with(unsafe { core::slice::from_raw_parts(start, end as usize - start as usize) })
}
fn state() -> [u64; 9]{
    let mut a = [0; 9];
    unsafe {
        asm!("csrr {}, satp", out(reg) a[0]);
        asm!("csrr {}, sstatus", out(reg) a[1]);
        asm!("csrr {}, sie", out(reg) a[2]);
        asm!("csrr {}, stvec", out(reg) a[3]);
        asm!("csrr {}, sscratch", out(reg) a[4]);
        asm!("csrr {}, sepc", out(reg) a[5]);
        asm!("csrr {}, scause", out(reg) a[6]);
        asm!("csrr {}, stval", out(reg) a[7]);
        asm!("csrr {}, scounteren", out(reg) a[8]);
    }
    a
}
fn join(id: u64){
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, 0);
    assert_eq!((status, reason), (0, 1));
}
fn reject(file: &[u8], count: u64, args: *const OslabArgument){
    let free = pages::free_count();
    let mut id = 123;
    assert_eq!(unsafe { task::oslab_task_create_args(file.as_ptr(), file.len() as u64, count, args, &mut id) }, -22);
    assert_eq!(id, 0);
    assert_eq!(pages::free_count(), free);
}
fn create(file: &[u8]) -> (u64, *mut c_void){
    let mut id = 0;
    let mut space = ptr::null_mut();
    assert_eq!(unsafe { task::oslab_task_create(file.as_ptr(), file.len() as u64, &mut id) }, 0);
    assert_eq!(unsafe { task::oslab_task_address_space(id, &mut space) }, 0);
    (id, space)
}

pub fn run(){
    let free = pages::free_count();
    let before = state();
    let file = image(ptr::addr_of!(lab7_exit_start), ptr::addr_of!(lab7_exit_end));
    let mut ids = Vec::new();
    for _ in 0..task::capacity() {ids.push(create(&file).0);}  // 填满任务槽后再试创建，检查失败时有没有多占内存
    let mut full = 123;
    assert_eq!(unsafe { task::oslab_task_create(file.as_ptr(), file.len() as u64, &mut full) }, -11);
    assert_eq!(full, 0);
    assert_eq!(task::oslab_task_run(), 0);
    for id in ids {join(id);}
    assert_eq!(pages::free_count(), free);
    assert_eq!(task::sleep_ticks(0, 0), Ok(0));
    assert_eq!(task::sleep_ticks(0, 1), Ok(1));
    assert_eq!(task::sleep_ticks(0, 100), Ok(1));
    assert_eq!(task::sleep_ticks(0, 101), Ok(2));  // 101纳秒需要两个计时单位，向下取整会早醒
    assert_eq!(task::sleep_ticks(1, 1), Ok(10000001));
    assert_eq!(task::sleep_ticks(-1, 0), Err(-22));
    assert_eq!(task::sleep_ticks(0, 1000000000), Err(-22));
    assert_eq!(task::sleep_ticks(i64::MAX, 0), Err(-75));
    let arg = OslabArgument { bytes: b"x".as_ptr(), length: 1 };
    reject(&file, 0, ptr::addr_of!(arg));
    reject(&file, 33, ptr::addr_of!(arg));
    reject(&file, 1, ptr::null());
    for bytes in [&b"\xff"[..], &b"a\0b"[..], &[b'x'; 256][..]] {
        let arg = OslabArgument { bytes: bytes.as_ptr(), length: bytes.len() as u64 };
        reject(&file, 1, ptr::addr_of!(arg));
    }
    let long = [b'x'; 255];
    let many: Vec<_> = (0..17).map(|_| OslabArgument { bytes: long.as_ptr(), length: 255 }).collect();
    reject(&file, 17, many.as_ptr());
    let mut text = [b'x'; 127];
    let args: Vec<_> = (0..32).map(|_| OslabArgument { bytes: text.as_ptr(), length: 127 }).collect();
    let mut id = 0;
    assert_eq!(unsafe { task::oslab_task_create_args(file.as_ptr(), file.len() as u64, 32, args.as_ptr(), &mut id) }, 0);
    text.fill(b'?');  // 创建后覆盖输入文本，子任务栈上的参数应该仍是原文
    assert_eq!(task::oslab_task_run(), 0);
    let mut space = ptr::null_mut();
    assert_eq!(unsafe { task::oslab_task_address_space(id, &mut space) }, 0);
    let mut registers = [0u64; 3];
    assert_eq!(unsafe { memory::oslab_space_copy_in(space, registers.as_mut_ptr().cast(), 0x20000, 24) }, 24);
    assert_eq!(registers[0], 32);
    assert_eq!(registers[1], registers[2] + 8);
    assert_eq!(registers[2] % 16, 0);
    let mut pointers = [0u64; 34];
    assert_eq!(unsafe { memory::oslab_space_copy_in(space, pointers.as_mut_ptr().cast(), registers[1], 272) }, 272);
    assert_eq!(&pointers[32..], &[0, 0]);
    for &address in &pointers[..32] {
        let mut bytes = [0; 128];
        assert_eq!(unsafe { memory::oslab_space_copy_in(space, bytes.as_mut_ptr().cast(), address, 128) }, 128);
        assert_eq!(&bytes[..127], &[b'x'; 127]);
        assert_eq!(bytes[127], 0);
    }
    join(id);
    let file = image(ptr::addr_of!(lab7_read_start), ptr::addr_of!(lab7_read_end));
    let (a, pa) = create(&file);
    assert_eq!(unsafe { memory::oslab_space_map_zeroed_range(pa, 0x30000, 1, 11) }, 0);
    assert_eq!(unsafe { memory::oslab_space_copy_out(pa, 0x30000, [0xccu8; 4].as_ptr().cast(), 4) }, 4);
    assert_eq!(task::oslab_task_set_stdin_owner(a), 0);
    assert_eq!(task::oslab_task_set_stdin_owner(u64::MAX), -2);
    for _ in 0..1000 {
        if task::waiting_input(a) {break;}
        assert_eq!(task::oslab_task_run_once(), 0);
    }
    assert!(task::waiting_input(a));
    let (b, pb) = create(&file);
    assert_eq!(unsafe { memory::oslab_space_map_zeroed_range(pb, 0x30000, 1, 11) }, 0);
    assert_eq!(unsafe { memory::oslab_space_copy_out(pb, 0x30000, [0xccu8; 4].as_ptr().cast(), 4) }, 4);
    assert_eq!(task::oslab_task_set_stdin_owner(b), 0);  // 等 A 阻塞再交给 B，检验旧的读请求是否会被正确取消
    unsafe { oslab_judge_input_uart([0u8].as_ptr(), 1) };  // 故意注入零字节，检查串口能否把它和没有输入区分开
    assert_eq!(task::oslab_task_run(), 0);
    for (space, expected) in [(pa, [-9i64, 0xcccccccc]), (pb, [1, 0xcccccc00])] {  // A 收到 -9 且缓冲不变，B 收到一个字节，只改最低八位
        let mut values = [0i64; 2];
        assert_eq!(unsafe { memory::oslab_space_copy_in(space, values.as_mut_ptr().cast(), 0x20000, 16) }, 16);
        assert_eq!(values, expected);
    }
    join(a);
    join(b);
    assert_eq!(task::oslab_task_set_stdin_owner(0), 0);
    assert_eq!(state(), before);
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB7 contract] PASS slots={} args=32 bytes=4096 handoff=-9 nul=1 time_rounding=true csr=true free={}", task::capacity(), free));
}

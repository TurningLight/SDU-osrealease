use core::{arch::{asm, global_asm}, ptr};
use crate::{console, memory, pages, task, trap};

global_asm!(include_str!("lab6_yield.S"));

unsafe extern "C" {
    static lab6_yield_start: u8;
    static lab6_yield_end: u8;
}

pub fn run(){
    let free = pages::free_count();
    let start = ptr::addr_of!(lab6_yield_start);
    let size = ptr::addr_of!(lab6_yield_end) as usize - start as usize;
    let file = crate::elf_checks::image_with(unsafe { core::slice::from_raw_parts(start, size) });
    let mut id = 0;
    let mut space = ptr::null_mut();
    unsafe {
        assert_eq!(task::oslab_task_create(file.as_ptr(), file.len() as u64, &mut id), 0);
        assert_eq!(task::oslab_task_address_space(id, &mut space), 0);
    }
    for stage in 1..=2 {  // 分两轮从内核进入用户程序，一轮只执行到下一次让出
        let caller = trap::save();
        unsafe { asm!("csrw sie, zero") };
        if stage == 2 {unsafe { asm!("csrsi sstatus, 2") };}
        let before = trap::save();
        trap::restore(before);
        let root = memory::satp();
        assert_eq!(task::oslab_task_run_once(), 0);
        let after = trap::save();
        assert_eq!(after, before);  // 对比让出前后的内核控制寄存器，下一行再核对页表根
        assert_eq!(memory::satp(), root);
        trap::restore(caller);
        let mut value = 0u64;
        assert_eq!(unsafe { memory::oslab_space_copy_in(space, ptr::addr_of_mut!(value).cast(), 0x20200, 8) }, 8);
        assert_eq!(value, stage);  // 先读到1再读到2，说明第二轮没有从程序开头重跑
    }
    let mut registers = [0u64; 32];
    assert_eq!(unsafe { memory::oslab_space_copy_in(space, registers.as_mut_ptr().cast(), 0x20000, 256) }, 256);
    for (n, &value) in registers.iter().enumerate() {
        let expected = match n {0 | 10 => 0, 2 => 0x21000, 17 => 124, 31 => 0x20000, _ => 24576 + n as u64};
        assert_eq!(value, expected, "yield register x{}", n);  // 按寄存器编号核对，a0 应变成 yield 的返回值0
    }
    let (mut status, mut reason) = (0, 0);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, 0);
    assert_eq!((status, reason), (7, 1));  // 退出值7和原因1一起表明程序从第二次暂停处继续并正常结束
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB6 yield] PASS rounds=2 gpr=31 csr=true resumed_exit=7 free={}", free));
}

use core::{arch::global_asm, ffi::c_void, ptr};
use crate::{console, dma, lab_api::OslabVgpuLease as Lease, memory, pages};

global_asm!(include_str!("lab12_probe.S"));

unsafe extern "C" {
    static lab12_probe_start: u8;
    static lab12_probe_end: u8;
}

fn copy(lease: &Lease) -> Lease{ Lease { owner: lease.owner, cookie: lease.cookie, cpu: lease.cpu, bytes: lease.bytes, gpa: lease.gpa } }

pub fn run(){
    let free = pages::free_count();
    let mut context = ptr::null_mut();
    let ops = unsafe { &*dma::oslab_dma_ops(&mut context) };
    let mut lease = Lease { owner: ptr::null_mut(), cookie: ptr::null_mut(), cpu: ptr::null_mut(), bytes: 0, gpa: 0 };
    assert!(unsafe { (ops.allocate)(context, 8192, 16384, &mut lease) });
    assert_eq!(lease.gpa % 16384, 0);
    let after = pages::free_count();
    for field in 0..5 {  // 一次只改租约的一个字段，检查借用、查地址、释放能否识别变化
        let mut bad = copy(&lease);
        match field {
            0 => bad.owner = ptr::null_mut(),
            1 => bad.cookie = (lease.cookie as usize + 1) as *mut c_void,
            2 => bad.cpu = lease.cpu.wrapping_byte_add(1),
            3 => bad.bytes += 1,
            _ => bad.gpa += 4096,
        }
        let mut output = u64::MAX;
        assert!(!unsafe { (ops.pin)(context, &mut bad) });
        assert!(!unsafe { (ops.gpa)(context, &bad, 0, 1, &mut output) });
        assert!(!unsafe { (ops.release)(context, &mut bad) });
        assert_eq!(output, u64::MAX);
        assert_eq!(pages::free_count(), after);
    }
    assert_eq!(pages::oslab_page_free(lease.gpa), -22);  // 连续 DMA 页属于租约，不能绕过租约当作普通单页释放
    assert!(unsafe { (ops.pin)(context, &mut lease) });
    assert!(unsafe { (ops.pin)(context, &mut lease) });
    assert!(!unsafe { (ops.release)(context, &mut lease) });
    unsafe { (ops.unpin)(context, &mut lease) };
    assert!(!unsafe { (ops.release)(context, &mut lease) });  // 借用两次只归还一次还有人在用，释放仍应失败
    unsafe { (ops.unpin)(context, &mut lease) };
    let stale = copy(&lease);
    assert!(unsafe { (ops.release)(context, &mut lease) });
    let mut old = stale;
    assert!(!unsafe { (ops.release)(context, &mut old) });  // 旧副本虽然保留原字段，登记已撤销，不能再释放同一段页
    let mut address = 9;
    assert!(!unsafe { (ops.gpa)(ptr::null_mut(), &old, 0, 1, &mut address) });
    assert_eq!(address, 9);
    let satp = memory::satp();
    let start = ptr::addr_of!(lab12_probe_start);
    let length = ptr::addr_of!(lab12_probe_end) as usize - start as usize;
    let file = crate::elf_checks::image_with(unsafe { core::slice::from_raw_parts(start, length) });
    let mut id = 0;
    assert_eq!(unsafe { crate::task::oslab_task_create(file.as_ptr(), file.len() as u64, &mut id) }, 0);
    let (mut status, mut reason) = (0, 0);
    assert_eq!(unsafe { crate::task::oslab_task_join(id, &mut status, &mut reason) }, 0);
    assert_eq!(reason, 2);  // 用户程序直接读内核设备地址应触发异常，随后核对页表已恢复
    assert_eq!(memory::satp(), satp);
    assert!(dma::clean());
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB12 contract] PASS forged_lease=false pin_count=true stale=false user_mmio=false free={}", free));
}

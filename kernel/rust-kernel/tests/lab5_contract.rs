use alloc::vec;
use alloc::vec::Vec;
use core::{arch::global_asm, ffi::c_void, ptr};
use crate::{console, elf, memory, pages, task};

global_asm!(include_str!("lab5_probe.S"));

unsafe extern "C" {
    static lab5_probe_start: u8;
    static lab5_probe_end: u8;
}

fn put16(b: &mut [u8], at: usize, n: u16){ b[at..at + 2].copy_from_slice(&n.to_le_bytes()); }
fn put32(b: &mut [u8], at: usize, n: u32){ b[at..at + 4].copy_from_slice(&n.to_le_bytes()); }
fn put64(b: &mut [u8], at: usize, n: u64){ b[at..at + 8].copy_from_slice(&n.to_le_bytes()); }

pub(crate) fn image_with(code: &[u8]) -> Vec<u8>{  // 把测试指令装进一个小型 ELF，代码段和读写数据段分开放
    let size = code.len();
    assert!(size < 4096);
    let mut bytes = vec![0u8; 0x3000];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    put16(&mut bytes, 16, 2);
    put16(&mut bytes, 18, 243);
    put32(&mut bytes, 20, 1);
    put64(&mut bytes, 24, 0x10000);
    put64(&mut bytes, 32, 64);
    put16(&mut bytes, 52, 64);
    put16(&mut bytes, 54, 56);
    put16(&mut bytes, 56, 2);
    for (i, flags, file, address, length) in [(0, 5, 0x1000, 0x10000, size as u64), (1, 6, 0x2000, 0x20000, 4096)] {
        let at = 64 + i * 56;
        put32(&mut bytes, at, 1);
        put32(&mut bytes, at + 4, flags);
        put64(&mut bytes, at + 8, file);
        put64(&mut bytes, at + 16, address);
        put64(&mut bytes, at + 32, length);
        put64(&mut bytes, at + 40, 4096);
        put64(&mut bytes, at + 48, 4096);
    }
    bytes[0x1000..0x1000 + size].copy_from_slice(code);
    bytes[0x2000 + 40..0x2000 + 48].fill(0xff);
    bytes[0x2040..0x2046].copy_from_slice(b"[IO5]\n");
    bytes[0x2ffe..0x3000].copy_from_slice(b"XY");
    bytes
}

fn image() -> Vec<u8>{
    let begin = ptr::addr_of!(lab5_probe_start);
    let size = ptr::addr_of!(lab5_probe_end) as usize - begin as usize;
    image_with(unsafe { core::slice::from_raw_parts(begin, size) })
}

fn reject(bytes: &[u8]){
    let before = pages::free_count();
    let copy = bytes.to_vec();
    let mut id = 123;
    assert_eq!(unsafe { task::oslab_task_create(bytes.as_ptr(), bytes.len() as u64, &mut id) }, -8);
    assert_eq!(id, 0);
    assert_eq!(bytes, copy);
    assert_eq!(pages::free_count(), before);  // 拒绝损坏的 ELF 后不能少掉物理页
}

pub fn run(){
    let baseline = pages::free_count();
    let original = image();
    for (at, n) in [(4, 1), (5, 2), (16, 3), (18, 62), (20, 0), (52, 63), (54, 55), (56, 0), (56, 17)] {
        let mut bad = original.clone();
        bad[at] = n;
        reject(&bad);
    }
    for (at, n) in [(32, 63), (32, u64::MAX - 3), (80, 0x10001), (104, 0), (112, 3), (112, 8192), (136, 0x10000), (136, 0x1000), (136, crate::abi::BRK_MAXIMUM)] {
        let mut bad = original.clone();
        put64(&mut bad, at, n);
        reject(&bad);
    }
    for flags in [0, 1, 2, 3, 7, 8] {  // 逐一换成不允许的段权限，检查装载器能否拒绝
        let mut bad = original.clone();
        put32(&mut bad, 68, flags);
        reject(&bad);
    }
    for kind in [0, 6, 0x6474e551] {
        let mut good = original.clone();
        put16(&mut good, 56, 3);
        put32(&mut good, 176, kind);
        assert_eq!(elf::parse(&good).unwrap().segments.len(), 2);
    }
    let mut sixteen = original.clone();
    put16(&mut sixteen, 56, 16);
    assert_eq!(elf::parse(&sixteen).unwrap().segments.len(), 2);
    let mut unaligned = vec![0u8; original.len() + 1];  // 多留一字节给起点偏移，检查从未对齐地址也能读出 ELF
    unaligned[1..].copy_from_slice(&original);
    let mut id = 123;
    unsafe {
        assert_eq!(task::oslab_task_create(ptr::null(), 0, &mut id), -22);
        assert_eq!(id, 0);
        assert_eq!(task::oslab_task_create(original.as_ptr(), original.len() as u64, ptr::null_mut()), -22);
        assert_eq!(task::oslab_task_create(unaligned[1..].as_ptr(), original.len() as u64, &mut id), 0);
        unaligned.fill(0xcc);  // 任务建好后故意覆盖原文件，运行成功说明装载器已经复制内容
        let mut second = 123;
        assert_eq!(task::oslab_task_create(original.as_ptr(), 63, &mut second), -8);
        assert_eq!(second, 0);
        let mut sentinel = 8usize as *mut c_void;
        assert_eq!(task::oslab_task_address_space(id + 1, &mut sentinel), -2);
        assert_eq!(sentinel as usize, 8);
        let mut space = ptr::null_mut();
        assert_eq!(task::oslab_task_address_space(id, &mut space), 0);
        assert_eq!(memory::oslab_space_destroy(space), -1);
        let (mut status, mut reason) = (77, 88);
        assert_eq!(task::oslab_task_join(id + 1, &mut status, &mut reason), -2);
        assert_eq!((status, reason), (77, 88));
        assert_eq!(task::oslab_task_join(id, ptr::null_mut(), &mut reason), -22);
        let _ = console::write_line(format_args!("[LAB5 write] begin"));
        assert_eq!(task::oslab_task_run(), 0);
        let _ = console::write_line(format_args!("[LAB5 write] end"));
        let mut values = [0i64; 6];
        assert_eq!(memory::oslab_space_copy_in(space, values.as_mut_ptr().cast(), 0x20000, 48), 48);
        assert_eq!(values, [-9, -75, -14, 0, 6, -1]);  // 前五项是 write 的返回值，最后的 -1 说明 exit 后的指令没有执行
        assert_eq!(task::oslab_task_join(id, &mut status, &mut reason), 0);
        assert_eq!((status, reason), (35, 1));  // 程序传入0x123，按低8位收取的0x23就是十进制35
        assert_eq!(task::oslab_task_join(id, &mut status, &mut reason), -2);  // 同一个任务第二次 join 应当找不到，不能重复释放
        assert_eq!((status, reason), (35, 1));
        assert_eq!(task::oslab_task_address_space(id, &mut sentinel), -2);
        assert_eq!(sentinel as usize, 8);
        let mut another = 0;
        assert_eq!(task::oslab_task_create(original.as_ptr(), original.len() as u64, &mut another), 0);
        assert!(another > id);
        let _ = console::write_line(format_args!("[LAB5 direct-join] begin"));
        assert_eq!(task::oslab_task_join(another, &mut status, &mut reason), 0);  // 省掉单独的 run，直接 join 也能推进任务并再次输出 IO5
        let _ = console::write_line(format_args!("[LAB5 direct-join] end"));
        assert_eq!((status, reason), (35, 1));
    }
    assert_eq!(pages::free_count(), baseline);
    let _ = console::write_line(format_args!("[LAB5 contract] PASS parser unaligned_input owned_copy write_errors exit_low8 join_once free={}", baseline));
}

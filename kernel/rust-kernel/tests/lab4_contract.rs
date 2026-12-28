use core::{arch::asm, ffi::c_void, ptr};
use crate::{console, lab_api::{OslabMapping, OslabUserResult}, memory::*, pages, trap, user::oslab_space_execute};

fn state() -> [u64; 8]{
    let mut values = [0; 8];
    unsafe {
        asm!("csrr {}, satp", out(reg) values[0]);
        asm!("csrr {}, sstatus", out(reg) values[1]);
        asm!("csrr {}, sie", out(reg) values[2]);
        asm!("csrr {}, stvec", out(reg) values[3]);
        asm!("csrr {}, sscratch", out(reg) values[4]);
        asm!("csrr {}, sepc", out(reg) values[5]);
        asm!("csrr {}, scause", out(reg) values[6]);
        asm!("csrr {}, stval", out(reg) values[7]);
    }
    values
}

pub fn run(){
    let baseline = pages::free_count();
    let mut a: *mut c_void = ptr::null_mut();
    let mut b: *mut c_void = ptr::null_mut();
    let mut pa = 0;
    let mut result = OslabUserResult { status: 77, reason: 88 };
    let mut mapping = OslabMapping { physical: 123, permissions: 456, page_bytes: 789 };
    unsafe {
        assert_eq!(oslab_space_create(ptr::null_mut()), -22);
        assert_eq!(oslab_space_create(&mut a), 0);
        assert_eq!(oslab_space_create(&mut b), 0);
        assert_eq!(pages::oslab_page_alloc(&mut pa), 0);
        for flags in [0, 1, 8, 10, 12 | 2, 16 | 9] {
            assert_eq!(oslab_space_map(a, 0x40000, pa, flags), -22);
            assert!(pages::owned(pa, pages::CALLER));
        }
        assert_eq!(oslab_space_map(a, 0x40001, pa, 11), -22);
        assert_eq!(oslab_space_map(a, 0x10000000, pa, 11), -17);
        assert_eq!(oslab_space_map(a, 0x40000, pa, 11), 0);
        assert_eq!(oslab_space_map(b, 0x40000, pa, 11), -22);  // 页已经归空间 A 所有，空间 B 不能再占用它
        assert_eq!(pages::oslab_page_free(pa), -22);
        let mut other = 0;
        assert_eq!(pages::oslab_page_alloc(&mut other), 0);
        assert_eq!(oslab_space_map(a, 0x40000, other, 11), -17);
        assert_eq!(pages::oslab_page_free(other), 0);
        assert_eq!(oslab_space_lookup(a, 0x50000, &mut mapping), -2);
        assert_eq!((mapping.physical, mapping.permissions, mapping.page_bytes), (123, 456, 789));
        let mut output = 123;
        assert_eq!(oslab_space_unmap(a, 0x50000, &mut output), -2);
        assert_eq!(output, 123);  // 撤销不存在的映射应当失败，调用者原来写的123必须保留
        assert_eq!(oslab_space_unmap(a, 0x40000, &mut output), 0);
        assert_eq!(output, pa);
        pages::ptr(pa).write_bytes(0xa5, 4096);
        assert_eq!(pages::oslab_page_free(pa), 0);
        assert_eq!(oslab_space_map_zeroed_range(a, 0x40000, 2, 11), 0);
        let mut zeros = [0xffu8; 8192];  // 先填满非零值，再读两张新页，避免把没复制误判为全零
        assert_eq!(oslab_space_copy_in(a, zeros.as_mut_ptr().cast(), 0x40000, 8192), 8192);
        assert!(zeros.iter().all(|&n| n == 0));
        let count = pages::free_count();
        assert_eq!(oslab_space_map_zeroed_range(a, 0, 0, 11), 0);
        assert_eq!(oslab_space_map_zeroed_range(a, u64::MAX - 4095, 2, 11), -22);
        assert_eq!(pages::free_count(), count);
        assert_eq!(oslab_space_copy_in(a, ptr::null_mut(), u64::MAX, 0), 0);
        assert_eq!(oslab_space_copy_out(a, u64::MAX, ptr::null(), 0), 0);
        assert_eq!(oslab_space_copy_in(a, zeros.as_mut_ptr().cast(), 0x40000, 1u64 << 63), -75);
        assert_eq!(oslab_space_copy_in(a, zeros.as_mut_ptr().cast(), 0x10000000, 1), -14);
        assert_eq!(oslab_space_execute(a, 0x10001, 0x50000, &mut result), -22);
        assert_eq!(oslab_space_execute(a, 0x10000, 0x50001, &mut result), -22);
        assert_eq!((result.status, result.reason), (77, 88));
        assert_eq!(oslab_space_map_zeroed_range(a, 0x10000, 1, 11), 0);
        let code = [0x00700513u32, 0x05d00893, 0x00000073];
        assert_eq!(oslab_space_copy_out(a, 0x10000, code.as_ptr().cast(), 12), 12);
        assert_eq!(oslab_space_unmap(a, 0x10000, &mut output), 0);
        assert_eq!(oslab_space_map(a, 0x10000, output, 13), 0);
        let original = state();
        for enabled in [false, true] {
            let saved = trap::save();
            asm!("csrw sie, zero");
            if enabled {asm!("csrsi sstatus, 2");}
            let before = state();
            assert_eq!(oslab_space_activate(a), 0);
            let active = state();
            assert_eq!(oslab_space_destroy(a), -16);  // 页表正被处理器使用，销毁请求应返回忙
            assert_eq!(oslab_space_execute(a, 0x10000, 0x42000, &mut result), 0);
            assert_eq!((result.status, result.reason), (7, 1));
            assert_eq!(state(), active);
            assert_eq!(oslab_space_activate(ptr::null_mut()), 0);
            assert_eq!(state(), before);
            asm!("csrci sstatus, 2");
            trap::restore(saved);
        }
        assert_eq!(state(), original);
        let code = [0x000202b7u32, 0x0002c503, 0x05d00893, 0x00000073];
        for h in [a, b] {
            assert_eq!(oslab_space_map_zeroed_range(h, 0x20000, 1, 11), 0);  // 给两个空间安排同一虚拟地址，后面分别写入65和66
            assert_eq!(oslab_space_map_zeroed_range(h, 0x30000, 1, 11), 0);
            if h == a {
                assert_eq!(oslab_space_unmap(h, 0x10000, &mut output), 0);
                assert_eq!(oslab_space_map(h, 0x10000, output, 11), 0);
            } else {
                assert_eq!(oslab_space_map_zeroed_range(h, 0x10000, 1, 11), 0);
            }
            assert_eq!(oslab_space_copy_out(h, 0x10000, code.as_ptr().cast(), 16), 16);
            assert_eq!(oslab_space_unmap(h, 0x10000, &mut output), 0);
            assert_eq!(oslab_space_map(h, 0x10000, output, 13), 0);
        }
        assert_eq!(oslab_space_copy_out(a, 0x20000, [65u8].as_ptr().cast(), 1), 1);
        assert_eq!(oslab_space_copy_out(b, 0x20000, [66u8].as_ptr().cast(), 1), 1);
        let mut values = [0u8; 2];
        for (i, h) in [a, b].into_iter().enumerate() {
            assert_eq!(oslab_space_copy_in(h, values.as_mut_ptr().add(i).cast(), 0x20000, 1), 1);
            assert_eq!(oslab_space_execute(h, 0x10000, 0x31000, &mut result), 0);
            assert_eq!((result.status, result.reason), (65 + i as i64, 1));  // 用户程序从同一地址取数并退出，返回值应随空间变化
        }
        assert_eq!(values, [65, 66]);
        assert_eq!(oslab_space_lookup(a, 0x20000, &mut mapping), 0);  // 再查页表确认两个空间实际用的是不同物理页
        let first = mapping.physical;
        assert_eq!(oslab_space_lookup(b, 0x20000, &mut mapping), 0);
        assert_ne!(first, mapping.physical);
        let _ = console::write_line(format_args!("[LAB4 isolation] PASS kernel=65,66 user=65,66 distinct=true"));
        assert_eq!(oslab_space_destroy(a), 0);
        assert_eq!(oslab_space_destroy(b), 0);
    }
    assert_eq!(pages::free_count(), baseline);
    let _ = console::write_line(format_args!("[LAB4 contract] PASS invalid ownership zeroed atomic_outputs csr_restore free={}", baseline));
}

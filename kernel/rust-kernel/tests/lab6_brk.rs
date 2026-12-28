use core::ptr;
use crate::{abi, brk::*, console, lab_api::OslabMapping, memory::*, pages};

pub fn run(){
    let free = pages::free_count();
    let mut a = ptr::null_mut();
    let mut b = ptr::null_mut();
    let mut map = OslabMapping { physical: 0, permissions: 0, page_bytes: 0 };
    unsafe {
        assert_eq!(oslab_space_brk(ptr::null_mut(), 1), 0);
        assert_eq!(oslab_space_brk_init(ptr::null_mut(), 0x13000), -22);
        assert_eq!(oslab_space_create(&mut a), 0);
        assert_eq!(oslab_space_create(&mut b), 0);
        assert_eq!(oslab_space_brk(a, 0), 0);
        assert_eq!(oslab_space_brk(a, 0x13000), 0);
        assert_eq!(oslab_space_brk_init(a, 0x13001), -22);
        assert_eq!(oslab_space_brk_init(a, 0x13000), 0);
        assert_eq!(oslab_space_brk_init(a, 0x14000), -17);
        assert_eq!(oslab_space_brk_init(b, 0x33000), 0);
        assert_eq!(oslab_space_brk(a, 0x13001), 0x13001);  // 只申请一字节也要建立第一页的映射
        assert_eq!(oslab_space_lookup(a, 0x13000, &mut map), 0);
        assert_eq!((map.permissions, map.page_bytes), (11, 4096));
        assert_eq!(oslab_space_copy_out(a, 0x13000, [0x5au8].as_ptr().cast(), 1), 1);
        assert_eq!(oslab_space_brk(a, 0x14011), 0x14011);
        assert_eq!(oslab_space_copy_out(a, 0x14000, [0x6bu8].as_ptr().cast(), 1), 1);
        let mut value = 0u8;
        assert_eq!(oslab_space_brk(a, 0x14001), 0x14001);  // 缩到第二页只留一个字节，下面仍应读到原来写入的0x6b
        assert_eq!(oslab_space_copy_in(a, ptr::addr_of_mut!(value).cast(), 0x14000, 1), 1);
        assert_eq!(value, 0x6b);
        assert_eq!(oslab_space_brk(a, 0x13007), 0x13007);
        assert_eq!(oslab_space_lookup(a, 0x14000, &mut map), -2);  // 堆尾已经退到第一页，第二页的映射应当消失
        assert_eq!(oslab_space_brk(a, 0x14001), 0x14001);
        assert_eq!(oslab_space_copy_in(a, ptr::addr_of_mut!(value).cast(), 0x14000, 1), 1);
        assert_eq!(value, 0);  // 再次跨页增长时，第二页原来的0x6b不能残留
        assert_eq!(oslab_space_brk(a, 0x13001), 0x13001);
        assert_eq!(oslab_space_map_zeroed_range(a, 0x15000, 1, 11), 0);
        let before = pages::free_count();
        assert_eq!(oslab_space_brk(a, 0x16000), 0x13001);  // 提前占住0x15000制造冲突，扩容失败应返回旧堆尾
        assert_eq!(pages::free_count(), before);
        assert_eq!(oslab_space_lookup(a, 0x14000, &mut map), -2);
        assert_eq!(oslab_space_copy_in(a, ptr::addr_of_mut!(value).cast(), 0x13000, 1), 1);
        assert_eq!(value, 0x5a);
        for bad in [0x12fff, abi::BRK_MAXIMUM + 1, u64::MAX] {
            assert_eq!(oslab_space_brk(a, bad), 0x13001);
        }
        assert_eq!(oslab_space_brk(b, 0), 0x33000);
        assert_eq!(oslab_space_brk(b, 0x33001), 0x33001);
        assert_eq!(oslab_space_brk(a, 0), 0x13001);  // 调整空间 B 后再查 A，确认两个堆尾互不影响
        assert_eq!(oslab_space_destroy(a), 0);
        assert_eq!(oslab_space_destroy(b), 0);
    }
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB6 brk] PASS bytes pages zeroed shrink conflict isolated free={}", free));
}

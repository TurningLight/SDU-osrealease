use alloc::{vec, vec::Vec};
use core::{ffi::c_void, ptr, slice};
use crate::{console, memory, minifs, pages};

fn put16(b: &mut [u8], at: usize, n: u16){ b[at..at + 2].copy_from_slice(&n.to_le_bytes()); }
fn put32(b: &mut [u8], at: usize, n: u32){ b[at..at + 4].copy_from_slice(&n.to_le_bytes()); }
fn put64(b: &mut [u8], at: usize, n: u64){ b[at..at + 8].copy_from_slice(&n.to_le_bytes()); }

fn image() -> Vec<u8>{
    let mut b = vec![0; 20480];
    b[..8].copy_from_slice(&crate::abi::MINIFS_MAGIC);
    for (at, n) in [(8, 2), (10, 64), (12, 64), (14, 48)] {put16(&mut b, at, n);}
    put32(&mut b, 16, 3);
    put32(&mut b, 20, 4096);
    for (at, n) in [(24, 64), (32, 4096), (40, 20480)] {put64(&mut b, at, n);}
    b[64] = 1;
    b[65] = 4;
    put32(&mut b, 68, 3);
    b[72..76].copy_from_slice(b"seed");
    for (at, offset, capacity) in [(120, 4096, 8192), (184, 12288, 4096), (248, 16384, 4096)] {
        put32(&mut b, at, offset);
        put32(&mut b, at + 4, capacity);
    }
    b[4096..4099].copy_from_slice(b"abc");
    b
}
fn mount(b: &mut [u8]){ assert_eq!(unsafe { minifs::oslab_minifs_mount(b.as_mut_ptr().cast(), b.len() as u64) }, 0); }
fn seed() -> (*const u8, u64){
    let mut data = ptr::null();
    let mut length = 0;
    assert_eq!(unsafe { minifs::oslab_minifs_lookup(b"seed".as_ptr(), 4, &mut data, &mut length) }, 0);
    (data, length)
}
fn call(space: *mut c_void, number: u64, args: [u64; 4]) -> Result<u64, i32>{
    minifs::dispatch(unsafe { memory::object(space).unwrap() }, number, args)
}
fn write(space: *mut c_void, address: u64, b: &[u8]){
    assert_eq!(unsafe { memory::oslab_space_copy_out(space, address, b.as_ptr().cast(), b.len() as u64) }, b.len() as i64);
}
fn read(space: *mut c_void, address: u64, b: &mut [u8]){
    assert_eq!(unsafe { memory::oslab_space_copy_in(space, b.as_mut_ptr().cast(), address, b.len() as u64) }, b.len() as i64);
}
fn permissions(space: *mut c_void, address: u64, flags: u64){
    let mut physical = 0;
    assert_eq!(unsafe { memory::oslab_space_unmap(space, address, &mut physical) }, 0);
    assert_eq!(unsafe { memory::oslab_space_map(space, address, physical, flags) }, 0);
}

pub fn run(){
    let free = pages::free_count();
    let mut original = image();
    mount(&mut original);
    assert_eq!(unsafe { minifs::oslab_minifs_mount(ptr::null_mut(), 64) }, -22);
    assert_eq!(unsafe { minifs::oslab_minifs_mount(original.as_mut_ptr().cast(), u64::MAX) }, -22);
    assert_eq!(unsafe { minifs::oslab_minifs_mount(usize::MAX as *mut c_void, 64) }, -22);
    for (at, value) in [(16, u32::MAX), (20, 0), (20, 4097), (68, 8193), (120, 8192), (184, 4096), (188, 0), (188, 4097), (248, 24576), (252, 8192)] {  // 分别破坏镜像尺寸和布局字段，检查挂载时能否拒绝
        let mut bad = original.clone();
        put32(&mut bad, at, value);
        let before = bad.clone();
        assert_eq!(unsafe { minifs::oslab_minifs_mount(bad.as_mut_ptr().cast(), bad.len() as u64) }, -22);
        assert_eq!(bad, before);
        let (p, n) = seed();
        assert_eq!(unsafe { slice::from_raw_parts(p, n as usize) }, b"abc");  // 新镜像被拒绝后再读旧文件，原来的正文应保持不变
    }
    for (at, value) in [(65, 49), (72, 0xff), (72, b'.'), (73, 0)] {
        let mut bad = original.clone();
        bad[at] = value;
        let before = bad.clone();
        assert_eq!(unsafe { minifs::oslab_minifs_mount(bad.as_mut_ptr().cast(), bad.len() as u64) }, -22);
        assert_eq!(bad, before);
    }
    let mut odd = vec![0; original.len() + 1];
    odd[1..].copy_from_slice(&original);
    mount(&mut odd[1..]);
    assert_eq!(seed().0, unsafe { odd.as_ptr().add(4097) });
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    mount(&mut original);
    let mut space = ptr::null_mut();
    assert_eq!(unsafe { memory::oslab_space_create(&mut space) }, 0);
    for address in [0x30000, 0x50000, 0x70000, 0x31000, 0x51000, 0x71000] {  // 交错分配物理页，检查文件名和正文跨页时是否按虚拟地址复制
        assert_eq!(unsafe { memory::oslab_space_map_zeroed_range(space, address, 1, 11) }, 0);
    }
    for address in [0x30000, 0x50000, 0x70000] {
        let a = unsafe { memory::object(space).unwrap() }.lookup(address).unwrap();
        let b = unsafe { memory::object(space).unwrap() }.lookup(address + 4096).unwrap();
        assert_ne!(a.physical + 4096, b.physical);
    }
    let name = 0x30ffe;
    let input = 0x50ffe;
    let output = 0x70ffe;
    let binary = [0, 0xff, 1, 2, 0, 0x80];
    write(space, name, b"seed");
    write(space, input, &binary);
    assert_eq!(call(space, 1031, [name, 4, input, 6]), Ok(0));
    assert_eq!(seed().1, 6);
    write(space, 0x51ffd, &[9, 8, 7]);
    let before = original.clone();
    assert_eq!(call(space, 1031, [name, 4, 0x51ffd, 6]), Err(-14));
    assert_eq!(original, before);  // 跨缺页写入已经失败，整个文件系统镜像必须和写入前一样
    assert_eq!(call(space, 1031, [name, 4, u64::MAX, 6]), Err(-75));
    assert_eq!(original, before);
    write(space, output, &[0xcc; 6]);
    permissions(space, 0x71000, 9);
    assert_eq!(call(space, 1030, [name, 4, output, 6]), Err(-14));
    let mut small = [0u8; 6];
    read(space, output, &mut small);
    assert_eq!(small, [0xcc; 6]);
    assert_eq!(original, before);
    permissions(space, 0x71000, 11);
    assert_eq!(call(space, 1030, [name, 4, output, 6]), Ok(6));
    read(space, output, &mut small);
    assert_eq!(small, binary);
    let large: Vec<u8> = (0..8192).map(|i| (i % 251) as u8).collect();
    write(space, 0x50000, &large);
    assert_eq!(call(space, 1031, [name, 4, 0x50000, 8192]), Ok(0));
    let before = original.clone();
    assert_eq!(call(space, 1031, [name, 4, u64::MAX, 8193]), Err(-27));
    assert_eq!(original, before);
    assert_eq!(call(space, 1030, [name, 4, 0x70000, u64::MAX]), Ok(8192));
    let mut result = vec![0; 8192];
    read(space, 0x70000, &mut result);
    assert_eq!(result, large);
    assert_eq!(call(space, 1031, [name, 4, u64::MAX, 0]), Ok(0));  // 长度为0时不用访问数据指针，可以把文件截为空文件
    assert_eq!(call(space, 1030, [name, 4, u64::MAX, 0]), Ok(0));
    assert_eq!(seed().1, 0);
    write(space, name, b"lost");
    assert_eq!(call(space, 1030, [name, 4, u64::MAX, 0]), Err(-2));
    assert_eq!(call(space, 1036, [name, 4, u64::MAX, 0]), Err(-2));
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    for number in [1028, 1029, 1030, 1031, 1035, 1036, 1037] {  // 卸载以后先报告没有根目录，不能再沿旧地址读写文件
        assert_eq!(call(space, number, [u64::MAX; 4]), Err(-2));
    }
    mount(&mut original);
    assert_eq!(seed().1, 0);
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    assert_eq!(unsafe { memory::oslab_space_destroy(space) }, 0);
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB9 contract] PASS layout_atomic=true odd=true scattered=true readonly=true capacity=8192 zero=true unmounted=-2 free={}", free));
}

use core::{ffi::c_void, ptr, slice};
use crate::{abi::{oslab_minifs_header as Header, oslab_minifs_entry as Entry}, console, memory::Space, pages, runtime};

#[derive(Clone, Copy)]
struct Root {
    address: usize,
    count: u32,
    slot: u32,
}

static ROOT: runtime::KernelCell<Option<Root>> = runtime::KernelCell::new(None);  // 实验9，当前挂载的是内存中的镜像，课程版关机后修改不会保留

fn valid_name(name: &[u8]) -> bool{
    !name.is_empty() && name.len() <= 48 && name[0].is_ascii_alphanumeric()
        && name.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl Root {
    fn entry(&self, index: u32) -> Entry{
        unsafe { ((self.address + 64 + index as usize * 64) as *const Entry).read_unaligned() }  // 跳过64字节镜像头，再按每个目录项64字节定位
    }
    fn find(&self, name: &[u8]) -> Option<(u32, Entry)>{
        (0..self.count).find_map(|i| {
            let e = self.entry(i);
            (e.state == 1 && &e.name[..e.name_length as usize] == name).then_some((i, e))  // 只在使用中的目录项里按完整名字查找
        })
    }
    fn store(&self, index: u32, entry: Entry){
        unsafe { ((self.address + 64 + index as usize * 64) as *mut Entry).write_unaligned(entry) };
    }
    fn remove(&self, index: u32){
        unsafe { ptr::write_bytes((self.address + 64 + index as usize * 64) as *mut u8, 0, 56) };  // 清空文件信息，保留这个槽的正文偏移和容量供以后复用
    }
}

unsafe fn validate(image: *mut c_void, bytes: u64) -> Result<Root, i32>{
    if image.is_null() || bytes < 64 || bytes > isize::MAX as u64
        || (image as usize).checked_add(bytes as usize).is_none() {return Err(-22);}
    let h = unsafe { image.cast::<Header>().read_unaligned() };  // 镜像起点可能没有自然对齐，按未对齐方式读头
    if h.magic != crate::abi::MINIFS_MAGIC || h.version != 2 || h.header_size != 64
        || h.entry_size != 64 || h.name_bytes != 48 || h.entry_count == 0
        || h.slot_size == 0 || h.slot_size % 4096 != 0 || h.entry_table_offset != 64
        || h.image_size != bytes || h.flags != 0 || h.reserved0 != 0 || h.reserved1 != 0 {return Err(-22);}
    let table_end = 64u64.checked_add((h.entry_count as u64).checked_mul(64).ok_or(-22)?).ok_or(-22)?;
    let mut next = table_end.checked_add(4095).ok_or(-22)? & !4095;  // 目录表结束后向上对齐到页边界，这里才是第一个数据槽
    if next != h.data_offset || next > bytes {return Err(-22);}
    let padding = unsafe { slice::from_raw_parts(image.cast::<u8>().add(table_end as usize), (next - table_end) as usize) };
    if padding.iter().any(|&b| b != 0) {return Err(-22);}
    let root = Root { address: image as usize, count: h.entry_count, slot: h.slot_size };
    for i in 0..root.count {
        let e = root.entry(i);
        if e.data_offset as u64 != next || e.capacity == 0 || e.capacity % 4096 != 0  // 当前槽必须接着上一个槽，容量也不能超出镜像
            || e.capacity as u64 > bytes - next {return Err(-22);}
        match e.state {
            0 => {
                let at = root.address + 64 + i as usize * 64;
                if unsafe { slice::from_raw_parts(at as *const u8, 56) }.iter().any(|&b| b != 0) {return Err(-22);}
            }
            1 => {
                let n = e.name_length as usize;
                if n > 48 || !valid_name(&e.name[..n]) || e.reserved0 != 0
                    || e.file_length > e.capacity || e.name[n..].iter().any(|&b| b != 0) {return Err(-22);}
                for j in 0..i {  // 只和前面已经验过的文件比较，拒绝同名目录项
                    let old = root.entry(j);
                    if old.state == 1 && old.name_length == e.name_length && old.name == e.name {return Err(-22);}
                }
            }
            _ => return Err(-22),
        }
        next = next.checked_add(e.capacity as u64).ok_or(-22)?;
    }
    if next != bytes {return Err(-22);}
    Ok(root)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_minifs_mount(image: *mut c_void, bytes: u64) -> i32{
    let _irq = pages::Irq::off();
    match unsafe { validate(image, bytes) } {
        Ok(root) => {ROOT.with(|r| *r = Some(root)); 0}  // 整个新镜像检查通过才换根，挂载失败时旧文件仍可访问
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_minifs_unmount() -> i32{
    let _irq = pages::Irq::off();
    ROOT.with(|r| *r = None);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_minifs_lookup(name: *const u8, length: u64, file: *mut *const u8, bytes: *mut u64) -> i32{
    let _irq = pages::Irq::off();
    if file.is_null() || bytes.is_null() || file as usize % 8 != 0 || bytes as usize % 8 != 0 {return -22;}
    unsafe { file.write(ptr::null()); bytes.write(0); }  // 查找失败时返回空指针和零长度，不留下上一次的文件地址
    if name.is_null() || length == 0 || length > 48 || (name as usize).checked_add(length as usize).is_none() {return -22;}
    let name = unsafe { slice::from_raw_parts(name, length as usize) };
    if !valid_name(name) {return -22;}
    ROOT.with(|r| {
        let Some(root) = r else {return -2;};
        let Some((_, e)) = root.find(name) else {return -2;};
        unsafe { file.write((root.address + e.data_offset as usize) as *const u8); bytes.write(e.file_length as u64); }
        0
    })
}

pub(crate) fn user_name(space: &Space, address: u64, length: u64) -> Result<([u8; 48], usize), i32>{
    if length == 0 {return Err(-22);}
    if length > 48 {return Err(-36);}
    let mut name = [0; 48];
    unsafe { space.copy(name.as_mut_ptr(), address, length, false)? };  // 先从用户空间取出文件名，跨页检查沿用实验4的复制接口
    let length = length as usize;
    if !valid_name(&name[..length]) {return Err(-22);}
    Ok((name, length))
}

fn information(space: &Space, address: u64, e: &Entry) -> Result<(), i32>{
    let info = crate::abi::oslab_file_info { name_length: e.name_length as u32, file_length: e.file_length, name: e.name };
    unsafe { space.copy(ptr::addr_of!(info).cast_mut().cast(), address, 56, true)? };
    Ok(())
}

pub fn dispatch(space: &Space, number: u64, args: [u64; 4]) -> Result<u64, i32>{
    let _irq = pages::Irq::off();
    ROOT.with(|r| {
        let root = (*r).ok_or(-2)?;
        if number == 1035 {
            if args[0] > root.count as u64 {return Err(-22);}
            for i in args[0] as u32..root.count {  // 1035 从上次返回的游标继续，空槽直接跳过
                let e = root.entry(i);
                if e.state == 1 {
                    information(space, args[1], &e)?;
                    return Ok(i as u64 + 1);  // 返回下一个槽号，到末尾才返回0
                }
            }
            return Ok(0);
        }
        let (name, length) = user_name(space, args[0], args[1])?;
        if number == 1037 {
            let (new, size) = user_name(space, args[2], args[3])?;
            let (index, mut e) = root.find(&name[..length]).ok_or(-2)?;
            if root.find(&new[..size]).is_some_and(|(other, _)| other != index) {return Err(-17);}  // 新名字若属于另一个文件就拒绝，避免覆盖原文件
            e.name = new;
            e.name_length = size as u8;
            root.store(index, e);  // 1037 只改原目录项，不搬正文，文件长度和容量也不变
            return Ok(0);
        }
        let found = root.find(&name[..length]);
        if number == 1028 {
            if found.is_some() {return Err(-17);}
            let index = (0..root.count).find(|&i| {
                let e = root.entry(i);
                e.state == 0 && e.capacity == root.slot  // 创建普通文件时只选符合普通文件容量的空槽
            }).ok_or(-28)?;
            let mut e = root.entry(index);
            e.state = 1;
            e.name_length = length as u8;
            e.name = name;
            root.store(index, e);
            return Ok(0);
        }
        let (index, mut e) = found.ok_or(-2)?;
        match number {
            1029 => {
                root.remove(index);
                Ok(0)
            }
            1030 => {
                let size = e.file_length as u64;
                if args[3] < size {return Err(-90);}  // 读缓冲装不下整个文件就返回 -90，不截断正文
                unsafe { space.copy((root.address + e.data_offset as usize) as *mut u8, args[2], size, true)? };
                Ok(size)
            }
            1031 => {
                if args[3] > e.capacity as u64 {return Err(-27);}  // 每个槽有固定容量，超出就返回 -27，不能写到下个文件
                unsafe { space.copy((root.address + e.data_offset as usize) as *mut u8, args[2], args[3], false)? };
                e.file_length = args[3] as u32;  // 用户内容完整复制成功后才修改文件长度
                root.store(index, e);
                Ok(0)
            }
            1036 => {information(space, args[2], &e)?; Ok(0)}  // 1036 按名字取文件信息，和目录遍历返回同一种结构
            _ => Err(-38),
        }
    })
}

unsafe extern "C" {
    static __ramdisk_start: u8;
    static __ramdisk_used_end: u8;
}

pub(crate) fn course_mount(){
    let start = ptr::addr_of!(__ramdisk_start);
    let bytes = ptr::addr_of!(__ramdisk_used_end) as usize - start as usize;  // 用链接器给出的实际镜像末端计算长度，排除未用的预留空间
    assert_eq!(unsafe { oslab_minifs_mount(start.cast_mut().cast(), bytes as u64) }, 0);
}

pub(crate) fn load_program(name: &[u8]) -> Result<crate::elf::Program, i32>{
    ROOT.with(|r| {
        let root = (*r).ok_or(-2)?;
        let (_, entry) = root.find(name).ok_or(-2)?;
        crate::elf::load(unsafe { slice::from_raw_parts((root.address + entry.data_offset as usize) as *const u8, entry.file_length as usize) })  // 实验10，只把文件实际长度交给 ELF 装载器，不能把整槽当程序
    })
}

pub fn run(){
    let free = pages::free_count();
    course_mount();
    let mut file = ptr::null();
    let mut bytes = 0;
    assert_eq!(unsafe { oslab_minifs_lookup(b"cat".as_ptr(), 3, &mut file, &mut bytes) }, 0);
    assert!(bytes >= 4);
    assert_eq!(unsafe { slice::from_raw_parts(file, 4) }, b"\x7fELF");  // 读出 cat 文件头的四字节标识，确认找到可执行文件
    assert_eq!(oslab_minifs_unmount(), 0);
    let _ = console::write_line(format_args!("[LAB9 mount] PASS course_cat_elf=true free={}", free));
    course_mount();
    unsafe { crate::teaching::run("files").expect("MiniFS files practice") };
    assert_eq!(unsafe { oslab_minifs_lookup(b"notes".as_ptr(), 5, &mut file, &mut bytes) }, 0);
    assert_eq!(unsafe { slice::from_raw_parts(file, bytes as usize) }, b"Hello from MiniFS!\n");
    ROOT.with(|r| {
        let root = r.unwrap();
        let (index, _) = root.find(b"notes").unwrap();
        root.remove(index);
    });
    assert_eq!(oslab_minifs_unmount(), 0);
    course_mount();
    unsafe {
        crate::teaching::run("files-rw").expect("MiniFS readback practice");
        crate::teaching::run("cat-notes").expect("MiniFS shared notes");  // 换一个程序读取刚写的 notes，检查多个任务是否看见同一份文件
        crate::teaching::run("ls").expect("MiniFS directory practice");
        crate::teaching::run("stat-notes").expect("MiniFS file information practice");
        crate::teaching::run("rename-notes").expect("MiniFS rename practice");
    }
    assert_eq!(unsafe { oslab_minifs_lookup(b"notes".as_ptr(), 5, &mut file, &mut bytes) }, -2);  // 改名后旧名应查不到，再通过新名字核对正文
    assert_eq!((file, bytes), (ptr::null(), 0));
    assert_eq!(unsafe { oslab_minifs_lookup(b"hello.txt".as_ptr(), 9, &mut file, &mut bytes) }, 0);
    assert_eq!(unsafe { slice::from_raw_parts(file, bytes as usize) }, b"Hello from MiniFS!\n");
    assert_eq!(oslab_minifs_unmount(), 0);
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB9 practice] PASS files files-rw cat-notes bytes=19 free={}", free));
    let _ = console::write_line(format_args!("[LAB9 extensions] PASS ls stat rename bytes=19 free={}", free));
    unsafe { crate::lab_api::oslab_judge_lab_9_testcase() };
    unsafe { crate::lab_api::oslab_judge_lab_9_group_extensions_testcase() };
    assert!(ROOT.with(|r| r.is_none()));
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB9 MiniFS] completed free={}", free));
}

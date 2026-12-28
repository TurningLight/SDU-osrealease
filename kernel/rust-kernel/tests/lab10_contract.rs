use alloc::{vec, vec::Vec};
use core::{arch::global_asm, ffi::c_void, ptr, slice};
use crate::{abi::{oslab_minifs_entry as Entry, oslab_minifs_header as Header, oslab_mq_record as Record}, console, memory, minifs, mq, pages, task};

global_asm!(include_str!("lab10_probe.S"));

unsafe extern "C" {
    static lab10_owner_start: u8;
    static lab10_owner_end: u8;
    static lab10_exit_start: u8;
    static lab10_exit_end: u8;
    static lab10_fault_start: u8;
    static lab10_fault_end: u8;
    static lab10_read_start: u8;
    static lab10_read_end: u8;
    fn oslab_judge_input_uart(bytes: *const u8, length: u64);
}

fn code(start: *const u8, end: *const u8) -> &'static [u8]{ unsafe { slice::from_raw_parts(start, end as usize - start as usize) } }
fn fixture(code: &[u8]) -> Vec<u8>{
    let elf = crate::elf_checks::image_with(code);
    let mut bytes = vec![0u8; 20480];
    let h = Header {
        magic: crate::abi::MINIFS_MAGIC, version: 2, header_size: 64, entry_size: 64,
        name_bytes: 48, entry_count: 2, slot_size: 4096, entry_table_offset: 64,
        data_offset: 4096, image_size: 20480, flags: 0, reserved0: 0, reserved1: 0,
    };
    unsafe { bytes.as_mut_ptr().cast::<Header>().write_unaligned(h) };
    for (index, name, length, offset, capacity) in [(0, &b"child"[..], elf.len(), 4096, 12288), (1, &b"bad"[..], 4, 16384, 4096)] {
        let mut entry = Entry { state: 1, name_length: name.len() as u8, reserved0: 0, file_length: length as u32, name: [0; 48], data_offset: offset, capacity };
        entry.name[..name.len()].copy_from_slice(name);
        unsafe { bytes.as_mut_ptr().add(64 + index * 64).cast::<Entry>().write_unaligned(entry) };
    }
    bytes[4096..16384].copy_from_slice(&elf);
    bytes[16384..16388].copy_from_slice(b"nope");
    assert_eq!(unsafe { minifs::oslab_minifs_mount(bytes.as_mut_ptr().cast(), bytes.len() as u64) }, 0);
    bytes
}
fn create(file: &[u8]) -> u64{
    let mut id = 0;
    assert_eq!(unsafe { task::oslab_task_create(file.as_ptr(), file.len() as u64, &mut id) }, 0);
    id
}
fn space(id: u64) -> *mut c_void{
    let mut handle = ptr::null_mut();
    assert_eq!(unsafe { task::oslab_task_address_space(id, &mut handle) }, 0);
    handle
}
fn read(id: u64, address: u64) -> i64{
    let mut value = 0;
    assert_eq!(unsafe { memory::oslab_space_copy_in(space(id), ptr::addr_of_mut!(value).cast(), address, 8) }, 8);
    value
}
fn write(id: u64, address: u64, value: u64){
    assert_eq!(unsafe { memory::oslab_space_copy_out(space(id), address, ptr::addr_of!(value).cast(), 8) }, 8);
}
fn owner(name: &[u8], exit: bool) -> (u64, u64){
    let file = crate::elf_checks::image_with(code(ptr::addr_of!(lab10_owner_start), ptr::addr_of!(lab10_owner_end)));
    let id = create(&file);
    let mut queue = 0;
    assert_eq!(unsafe { mq::oslab_mq_create(id, &mut queue) }, 0);
    for (at, value) in [(0, queue), (8, 0), (16, 0), (24, u64::from(exit)), (32, name.len() as u64)] {write(id, 0x20000 + at, value);}
    assert_eq!(unsafe { memory::oslab_space_copy_out(space(id), 0x20040, name.as_ptr().cast(), name.len() as u64) }, name.len() as i64);
    assert_eq!(task::oslab_task_set_stdin_owner(id), 0);
    (id, queue)
}
fn launch(owner: u64) -> i64{
    let previous = crate::sched::preemption(false);
    assert_eq!(task::oslab_task_run_once(), 0);
    crate::sched::preemption(previous);
    let child = read(owner, 0x20008);
    assert_ne!(child, 0);
    child
}
fn join(id: u64, expected: i32){
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, 0);
    assert_eq!((status, reason), (expected, 1));
}
fn gone(id: u64){
    let mut p = 8usize as *mut c_void;
    assert_eq!(unsafe { task::oslab_task_address_space(id, &mut p) }, -2);
    assert_eq!(p as usize, 8);
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, -2);
    assert_eq!((status, reason), (99, 99));
}
fn notice(owner: u64, child: u64, status: i32, reason: u32){
    let mut bytes = [0u8; 96];
    assert_eq!(unsafe { memory::oslab_space_copy_in(space(owner), bytes.as_mut_ptr().cast(), 0x20100, 96) }, 96);
    assert_eq!(read(owner, 0x20010), 0);
    assert_eq!(unsafe { bytes.as_ptr().cast::<Record>().read_unaligned() }, Record {
        kind: 2, payload_length: 0, source_task_id: child, completion_status: status,
        completion_reason: reason, reserved_zero: 0, payload: [0; 64],
    });
}
fn wait_read(child: u64){
    for _ in 0..1000 {
        if task::waiting_input(child) {return;}
        assert_eq!(task::oslab_task_run_once(), 0);
    }
    panic!("child did not wait for input");
}
fn wait_value(child: u64, address: u64, expected: i64){
    for _ in 0..1000 {
        if read(child, address) == expected {return;}
        assert_eq!(task::oslab_task_run_once(), 0);
    }
    panic!("child did not publish read result");
}

pub fn run(){
    let free = pages::free_count();
    let exit_code = code(ptr::addr_of!(lab10_exit_start), ptr::addr_of!(lab10_exit_end));
    let mut image = fixture(exit_code);
    let file = crate::elf_checks::image_with(exit_code);
    let (parent, queue) = owner(b"bad", true);
    assert_eq!(launch(parent), -8);  // 文件存在但 ELF 格式错误，启动要返回 -8
    assert_eq!(task::stdin_owner(), parent);
    assert_eq!(mq::check_binding(parent, queue), Ok(()));
    join(parent, 0);
    let next = create(&file);
    assert_eq!(next, parent + 1);  // 启动失败没有消耗任务号，下一次成功创建的编号应紧接着父任务
    join(next, 7);
    for pages_left in [0, 1] {  // 分别只剩0页和1页，检查装不下程序时是否保留父任务的前台
        let (parent, queue) = owner(b"child", true);
        let before = pages::free_count();
        let mut held = Vec::new();
        while pages::free_count() > pages_left {held.push(pages::alloc(pages::CALLER).unwrap());}
        assert_eq!(launch(parent), -12);
        assert_eq!(pages::free_count(), pages_left);
        assert_eq!(task::stdin_owner(), parent);
        assert_eq!(mq::check_binding(parent, queue), Ok(()));
        for page in held {pages::release(page, pages::CALLER).unwrap();}
        assert_eq!(pages::free_count(), before);
        join(parent, 0);
        let next = create(&file);
        assert_eq!(next, parent + 1);
        join(next, 7);
    }
    let (parent, queue) = owner(b"child", true);
    let children: Vec<_> = (1..task::capacity()).map(|_| create(&file)).collect();
    assert_eq!(launch(parent), -12);
    assert_eq!(task::stdin_owner(), parent);
    assert_eq!(mq::check_binding(parent, queue), Ok(()));
    join(parent, 0);
    let next = create(&file);
    assert_eq!(next, children.last().unwrap() + 1);
    for child in children {join(child, 7);}
    join(next, 7);
    let (parent, _) = owner(b"child", false);
    let child = launch(parent) as u64;
    join(child, 7);
    gone(child);
    assert_eq!(task::oslab_task_run(), 0);
    notice(parent, child, 7, 1);  // 子任务已经由 join 收取，父任务仍应收到一次完成通知
    join(parent, 0);
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    image.clear();
    image = fixture(code(ptr::addr_of!(lab10_fault_start), ptr::addr_of!(lab10_fault_end)));
    let (parent, _) = owner(b"child", false);
    let child = launch(parent) as u64;
    assert_eq!(task::oslab_task_run(), 0);
    gone(child);
    notice(parent, child, -1, 2);  // 异常退出时通知里的状态为 -1，原因2表示用户故障
    join(parent, 0);
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    image.clear();
    image = fixture(code(ptr::addr_of!(lab10_read_start), ptr::addr_of!(lab10_read_end)));
    let (parent, queue) = owner(b"child", false);
    let child = launch(parent) as u64;
    wait_read(child);
    assert_eq!(mq::oslab_mq_destroy(parent, queue), 0);  // 子任务等输入时删除通知队列，前台应交还父任务
    assert_eq!(task::stdin_owner(), parent);
    assert_eq!(task::oslab_task_set_stdin_owner(child), 0);
    unsafe { oslab_judge_input_uart(b"Z".as_ptr(), 1) };
    wait_value(child, 0x20008, -9);
    assert_eq!(read(child, 0x20000) & 255, 0);
    wait_value(child, 0x20010, 1);
    assert_eq!(read(child, 0x20000) & 255, b'Z' as i64);  // 旧请求已经取消，只有新发起的读才能拿到 Z
    assert_eq!(task::oslab_task_run(), 0);
    gone(child);
    assert_eq!(read(parent, 0x20010), -43);
    join(parent, 0);
    let (parent, _) = owner(b"child", true);
    let child = launch(parent) as u64;
    write(child, 0x20018, 1);
    wait_read(child);
    while task::is_live(parent) {assert_eq!(task::oslab_task_run_once(), 0);}
    assert_eq!(task::stdin_owner(), child);  // 父任务先结束，仍在前台的子任务应能继续读输入
    unsafe { oslab_judge_input_uart(b"Q".as_ptr(), 1) };
    wait_value(child, 0x20008, 1);
    assert_eq!(read(child, 0x20000) & 255, b'Q' as i64);
    assert_eq!(task::oslab_task_run(), 0);
    gone(child);
    join(parent, 0);
    assert_eq!(minifs::oslab_minifs_unmount(), 0);
    drop(image);
    assert_eq!(task::stdin_owner(), 0);
    assert!(mq::clean());
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB10 contract] PASS rollback=elf,oom,slots ids=true join=true trap=true cancel_epoch=true owner_exit=true free={}", free));
}

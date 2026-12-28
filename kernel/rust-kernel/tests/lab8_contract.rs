use alloc::vec::Vec;
use core::{arch::global_asm, ffi::c_void, ptr};
use crate::{abi::{oslab_mq_message as Message, oslab_mq_record as Record}, console, memory, mq, pages, task};

global_asm!(include_str!("lab8_probe.S"));

unsafe extern "C" {
    static lab8_recv_start: u8;
    static lab8_recv_end: u8;
}

fn image() -> Vec<u8>{
    let start = ptr::addr_of!(lab8_recv_start);
    let length = ptr::addr_of!(lab8_recv_end) as usize - start as usize;
    crate::elf_checks::image_with(unsafe { core::slice::from_raw_parts(start, length) })
}
fn create(file: &[u8], queue: u64) -> (u64, *mut c_void){
    let mut id = 0;
    let mut space = ptr::null_mut();
    unsafe {
        assert_eq!(task::oslab_task_create(file.as_ptr(), file.len() as u64, &mut id), 0);
        assert_eq!(task::oslab_task_address_space(id, &mut space), 0);
        assert_eq!(memory::oslab_space_map_zeroed_range(space, 0x30000, 1, 11), 0);
        assert_eq!(memory::oslab_space_copy_out(space, 0x30000, [0xccu8; 96].as_ptr().cast(), 96), 96);
        assert_eq!(memory::oslab_space_copy_out(space, 0x20000, ptr::addr_of!(queue).cast(), 8), 8);
    }
    (id, space)
}
fn wait(id: u64){
    for _ in 0..1000 {
        if task::waiting_message(id) {break;}
        assert_eq!(task::oslab_task_run_once(), 0);
    }
    assert!(task::waiting_message(id));
}
fn received(space: *mut c_void, result: i64, message: Option<&Message>){
    let mut value = 99i64;
    let mut bytes = [0u8; 96];
    unsafe {
        assert_eq!(memory::oslab_space_copy_in(space, ptr::addr_of_mut!(value).cast(), 0x20008, 8), 8);
        assert_eq!(memory::oslab_space_copy_in(space, bytes.as_mut_ptr().cast(), 0x30000, 96), 96);
    }
    assert_eq!(value, result);
    if let Some(message) = message {
        let record = unsafe { bytes.as_ptr().cast::<Record>().read_unaligned() };
        assert_eq!(record, Record {
            kind: 1, payload_length: message.payload_length, source_task_id: 0,
            completion_status: 0, completion_reason: 0, reserved_zero: 0, payload: message.payload,
        });
    } else {assert_eq!(bytes, [0xcc; 96]);}
}
fn join(id: u64){
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, 0);
    assert_eq!((status, reason), (0, 1));
}
fn queue() -> u64{
    let mut id = 0;
    assert_eq!(unsafe { mq::oslab_mq_create(0, &mut id) }, 0);
    id
}
fn send(id: u64, message: &Message){ assert_eq!(unsafe { mq::oslab_mq_send(0, id, message) }, 0); }

pub fn run(){
    let free = pages::free_count();
    let file = image();
    let first = queue();
    let empty = Message { requested_kind: 0, payload_length: 0, payload: [0; 64] };
    assert_eq!(unsafe { mq::oslab_mq_create(0, ptr::null_mut()) }, -22);
    for id in [0, 1u64 << 63, (1u64 << 32) | 16] {
        assert_eq!(mq::oslab_mq_destroy(0, id), -22);
        assert_eq!(unsafe { mq::oslab_mq_send(0, id, &empty) }, -22);
    }
    let mut invalid = 123;
    assert_eq!(unsafe { mq::oslab_mq_create(u64::MAX, &mut invalid) }, -22);
    assert_eq!(invalid, 0);
    assert_eq!(unsafe { mq::oslab_mq_send(u64::MAX, first, &empty) }, -22);
    let (a, pa) = create(&file, first);
    wait(a);
    let mut physical = 0;
    unsafe {
        assert_eq!(memory::oslab_space_unmap(pa, 0x30000, &mut physical), 0);
        assert_eq!(memory::oslab_space_map(pa, 0x30000, physical, 9), 0);  // 接收者睡着后把接收页改为只读，唤醒时必须重新检查写权限
    }
    send(first, &empty);
    assert_eq!(task::oslab_task_run(), 0);
    received(pa, -14, None);  // 接收失败返回 -14，这条消息应当仍在队首
    join(a);
    let (b, pb) = create(&file, first);
    assert_eq!(task::oslab_task_run(), 0);
    received(pb, 0, Some(&empty));  // 第二个任务还能取到原消息，说明失败的接收没有把消息丢掉
    join(b);
    assert_eq!(mq::oslab_mq_destroy(0, first), 0);
    let old = queue();
    let (c, pc) = create(&file, old);
    wait(c);
    send(old, &empty);
    assert!(!task::waiting_message(c));
    assert_eq!(mq::oslab_mq_destroy(0, old), 0);
    let new = queue();
    assert_eq!(new as u32, old as u32);
    assert_eq!(new >> 32, (old >> 32) + 1);  // 同一槽位重新创建后代数加一，之前的队列号已经失效
    let mut binary = empty;
    binary.payload_length = 2;
    binary.payload[1] = 0xff;
    send(new, &binary);
    assert_eq!(task::oslab_task_run(), 0);
    received(pc, -43, None);  // 旧接收者应得到 -43，不能把新队列的消息拿走
    join(c);
    let (d, pd) = create(&file, new);
    assert_eq!(task::oslab_task_run(), 0);
    received(pd, 0, Some(&binary));  // 正确接收开头含零的二进制数据，不能按字符串截断
    join(d);
    assert_eq!(mq::oslab_mq_destroy(0, new), 0);
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB8 contract] PASS wake_revalidate readonly=-14 stale=-43 intact=true zero_binary=true free={}", free));
}

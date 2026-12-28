use alloc::{collections::VecDeque, vec::Vec};
use crate::{abi::{oslab_mq_message as Message, oslab_mq_record as Record}, console, memory::Space, pages, runtime};

const SLOTS: usize = 16;  // 实验8，系统最多同时使用16个队列
const DEPTH: usize = 16;  // 每个队列最多保留16条尚未取走的消息
const LAST: u32 = 0x7fffffff;
const EMPTY: Record = Record { kind: 0, payload_length: 0, source_task_id: 0, completion_status: 0, completion_reason: 0, reserved_zero: 0, payload: [0; 64] };

struct Queue {
    generation: u32,
    owner: Option<u64>,
    records: [Record; DEPTH],
    head: usize,
    length: usize,
    waiters: VecDeque<u64>,  // 没有消息时按先后顺序登记接收任务
    binding: Option<(u64, bool)>,
}

impl Queue {
    const fn empty() -> Self { Self { generation: 0, owner: None, records: [EMPTY; DEPTH], head: 0, length: 0, waiters: VecDeque::new(), binding: None } }
    fn id(&self, slot: usize) -> u64{ (self.generation as u64) << 32 | slot as u64 }  // 高32位存代数，低32位存槽号，重建后槽位相同但编号不同
}

static QUEUES: runtime::KernelCell<[Queue; SLOTS]> = runtime::KernelCell::new([const { Queue::empty() }; SLOTS]);

fn decode(id: u64) -> Result<(usize, u32), i32>{
    let slot = id as u32 as usize;
    let generation = (id >> 32) as u32;
    if slot >= SLOTS || generation == 0 || generation > LAST {Err(-22)} else {Ok((slot, generation))}
}
fn live(queues: &[Queue; SLOTS], id: u64) -> Result<usize, i32>{
    let (slot, generation) = decode(id)?;
    if queues[slot].owner.is_none() || queues[slot].generation != generation {Err(-43)} else {Ok(slot)}  // 队列已删除或代数变了就返回 -43，旧编号不能访问新队列
}
fn next_generation(generation: u32) -> Option<u32>{ if generation < LAST {Some(generation + 1)} else {None} }

pub(crate) fn create(owner: u64) -> Result<u64, i32>{
    QUEUES.with(|queues| {
        for (slot, queue) in queues.iter_mut().enumerate() {
            if queue.owner.is_none() {
                if let Some(next) = next_generation(queue.generation) {
                    queue.generation = next;  // 每次重用空槽都换一代，代数耗尽的槽不再分配
                    queue.owner = Some(owner);
                    queue.head = 0;
                    queue.length = 0;
                    queue.waiters.clear();
                    queue.binding = None;
                    return Ok(queue.id(slot));
                }
            }
        }
        Err(-28)
    })
}

pub(crate) fn destroy(owner: u64, id: u64) -> Result<(Vec<u64>, Option<u64>), i32>{
    QUEUES.with(|queues| {
        let slot = live(queues, id)?;
        let queue = &mut queues[slot];
        if queue.owner != Some(owner) {return Err(-1);}  // 只有创建者能主动删除这个队列
        let child = queue.binding.take().and_then(|(id, foreground)| foreground.then_some(id));
        queue.owner = None;
        queue.head = 0;
        queue.length = 0;
        queue.records.fill(EMPTY);
        Ok((queue.waiters.drain(..).collect(), child))  // 带回所有等待者，删除后也要让它们醒来处理失效的队列号
    })
}

pub(crate) fn send(source: u64, id: u64, copy: impl FnOnce() -> Result<Message, i32>) -> Result<Option<u64>, i32>{
    QUEUES.with(|queues| {
        let slot = live(queues, id)?;
        let queue = &mut queues[slot];
        if queue.binding.is_some() {return Err(-16);}  // 实验10，为子任务完成通知留出的队列不能再塞普通消息
        let message = copy()?;
        let length = message.payload_length as usize;
        if message.requested_kind != 0 || length > 64 || message.payload[length..].iter().any(|&b| b != 0) {return Err(-22);}  // 有效载荷最多64字节，长度以外的填充必须全为零
        if queue.length == DEPTH {return Err(-11);}
        let index = (queue.head + queue.length) % DEPTH;  // 消息放在环形数组的队尾，读写顺序和发送顺序一致
        queue.records[index] = Record {
            kind: 1, payload_length: message.payload_length, source_task_id: source,  // 类型1是普通消息，来源由内核记录当前任务号
            completion_status: 0, completion_reason: 0, reserved_zero: 0, payload: message.payload,
        };
        queue.length += 1;
        Ok(queue.waiters.pop_front())  // 优先唤醒等待最久的接收者
    })
}

pub(crate) fn receive(receiver: u64, id: u64, space: &Space, address: u64) -> Result<bool, i32>{
    QUEUES.with(|queues| {
        let slot = live(queues, id)?;
        let queue = &mut queues[slot];
        space.validate(address, 96, true)?;  // 先确认能写下整条96字节记录，坏地址不能消耗消息
        if queue.length == 0 {
            if !queue.waiters.contains(&receiver) {queue.waiters.push_back(receiver);}  // 空队列时同一个接收者只登记一次，避免重复唤醒
            return Ok(false);
        }
        let record = &queue.records[queue.head];
        unsafe { space.copy((record as *const Record).cast_mut().cast(), address, 96, true)? };  // 复制失败直接返回，队首和完成通知的预约都留给下次重试
        if record.kind == 2 {queue.binding = None;}  // 成功读走类型2的通知后才允许再次预约
        queue.records[queue.head] = EMPTY;
        queue.head = (queue.head + 1) % DEPTH;
        queue.length -= 1;
        queue.waiters.retain(|&id| id != receiver);
        Ok(true)
    })
}

pub(crate) fn available(id: u64) -> bool{
    QUEUES.with(|q| match live(q, id) {Ok(i) => q[i].length > 0, Err(_) => true})
}

pub(crate) fn remove_waiter(id: u64){
    QUEUES.with(|queues| {for q in queues {q.waiters.retain(|&waiter| waiter != id);}});
}

pub(crate) fn on_exit(owner: u64, status: i64, reason: u64) -> Vec<u64>{
    QUEUES.with(|queues| {
        let mut wake = Vec::new();
        for queue in queues {
            queue.waiters.retain(|&waiter| waiter != owner);
            if queue.owner == Some(owner) {  // 队列主人退出要清空消息和绑定，再唤醒所有等待者
                queue.owner = None;
                queue.head = 0;
                queue.length = 0;
                queue.records.fill(EMPTY);
                queue.binding = None;
                wake.extend(queue.waiters.drain(..));
            } else if queue.binding.is_some_and(|(child, _)| child == owner) {
                assert_eq!(queue.length, 0);
                queue.records[queue.head] = Record {
                    kind: 2, payload_length: 0, source_task_id: owner,  // 类型2是子任务完成通知，来源填退出的子任务号
                    completion_status: if reason == 1 {status as i32 & 255} else {-1},  // 正常退出带回低8位状态，异常结束用 -1 并另记原因
                    completion_reason: reason as u32, reserved_zero: 0, payload: [0; 64],
                };
                queue.length = 1;
                wake.extend(queue.waiters.drain(..));
            }
        }
        wake
    })
}

fn can_bind(queues: &[Queue; SLOTS], owner: u64, id: u64) -> Result<usize, i32>{
    let slot = live(queues, id)?;
    let queue = &queues[slot];
    if queue.owner != Some(owner) {return Err(-1);}
    if queue.length != 0 || queue.binding.is_some()  // 队列必须为空且没有预约，同一个所有者也不能重复预约
        || queues.iter().any(|q| q.owner == Some(owner) && q.binding.is_some()) {return Err(-16);}
    Ok(slot)
}

pub(crate) fn check_binding(owner: u64, id: u64) -> Result<(), i32>{
    QUEUES.with(|queues| can_bind(queues, owner, id).map(|_| ()))
}

pub(crate) fn bind(owner: u64, id: u64, child: u64, foreground: bool) -> Result<(), i32>{
    QUEUES.with(|queues| {
        let slot = can_bind(queues, owner, id)?;
        if queues.iter().any(|q| q.binding.is_some_and(|(bound, _)| bound == child)) {return Err(-16);}
        queues[slot].binding = Some((child, foreground));  // 记下由哪个子任务触发通知，以及是否需要处理前台交接
        Ok(())
    })
}

fn after_destroy(owner: u64, result: (Vec<u64>, Option<u64>)){
    let (waiters, child) = result;
    if let Some(child) = child {crate::task::cancel_foreground(owner, child);}  // 销毁前台子任务的通知队列时还要撤回前台交接
    for waiter in waiters {crate::task::wake_message(waiter);}
}

fn identity(id: u64) -> Result<(), i32>{ if id == 0 || crate::task::is_live(id) {Ok(())} else {Err(-22)} }

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_mq_create(owner: u64, out: *mut u64) -> i32{
    let _irq = pages::Irq::off();
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    unsafe { out.write(0) };
    match identity(owner).and_then(|_| create(owner)) {
        Ok(id) => {unsafe { out.write(id) }; 0}
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_mq_destroy(owner: u64, id: u64) -> i32{
    let _irq = pages::Irq::off();
    if let Err(e) = identity(owner) {return e;}
    match destroy(owner, id) {
        Ok(result) => {after_destroy(owner, result); 0}
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_mq_send(source: u64, id: u64, message: *const Message) -> i32{
    let _irq = pages::Irq::off();
    if message.is_null() || (message as usize) % 8 != 0 {return -22;}
    if let Err(e) = identity(source) {return e;}
    match send(source, id, || Ok(unsafe { message.read() })) {
        Ok(waiter) => {if let Some(waiter) = waiter {crate::task::wake_message(waiter);} 0}
        Err(e) => e,
    }
}

pub fn dispatch(number: u64, id: u64, address: u64) -> Result<Option<u64>, i32>{
    match number {
        1024 => create(crate::task::current_id()).map(Some),  // 1024到1027依次负责创建、发送、接收和销毁
        1025 => crate::task::send_message(id, address).map(|_| Some(0)),
        1026 => crate::task::receive_message(id, address),
        1027 => match destroy(crate::task::current_id(), id) {
            Ok(result) => {after_destroy(crate::task::current_id(), result); Ok(Some(0))}
            Err(e) => Err(e),
        },
        _ => Err(-38),
    }
}

pub fn run(){
    let free = pages::free_count();
    let previous = crate::sched::preemption(false);
    unsafe {
        crate::teaching::run("mq-fifo").expect("FIFO message practice");  // 先检查先进先出，再让两个任务互相发送和接收
        crate::teaching::run("mq").expect("message ping pong");
    }
    crate::sched::preemption(previous);
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB8 practice] PASS FIFO ping-pong free={}", free));
    unsafe { crate::lab_api::oslab_judge_lab_8_testcase() };
    assert_eq!(next_generation(0), Some(1));
    assert_eq!(next_generation(LAST - 1), Some(LAST));
    assert_eq!(next_generation(LAST), None);
    assert_eq!(pages::free_count(), free);
    assert!(clean());  // 验收收尾时连等待名单和预约关系也应清空
    let _ = console::write_line(format_args!("[LAB8 queue] completed free={} active=0", free));
}

pub(crate) fn clean() -> bool{
    QUEUES.with(|queues| queues.iter().all(|q| q.owner.is_none() && q.length == 0 && q.waiters.is_empty() && q.binding.is_none()))
}

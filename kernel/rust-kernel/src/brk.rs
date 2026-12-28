use core::ffi::c_void;
use crate::{abi, console, memory::{self, Space}, pages};

fn ceil(address: u64) -> u64{ (address + 4095) & !4095 }  // 把字节地址向上取整到页边界，刚好对齐时不多算一页

impl Space {
    pub(crate) fn init_brk(&mut self, initial: u64) -> Result<(), i32>{
        if self.heap_base != 0 {return Err(-17);}
        if initial < memory::USER_START || initial > abi::BRK_MAXIMUM || initial % 4096 != 0 {return Err(-22);}
        self.heap_base = initial;  // 堆底固定，收缩时不能越过它盖到程序的数据段
        self.heap_end = initial;  // 初始化时堆尾等于堆底，暂时不申请物理页
        Ok(())
    }

    pub(crate) fn set_brk(&mut self, requested: u64) -> u64{
        let old = self.heap_end;
        if self.heap_base == 0 || requested == 0 || requested == old {return old;}  // 请求0只查询堆尾，失败时也用原堆尾告诉程序大小没变
        if requested < self.heap_base || requested > abi::BRK_MAXIMUM {return old;}  // 下界保护装载段，上界给栈和保护页留出空间
        let old_end = ceil(old);
        let new_end = ceil(requested);  // 比较取整后的两个边界，同一页内增减只需修改字节地址
        if new_end > old_end {
            if self.zeroed(old_end, (new_end - old_end) / 4096, 11).is_err() {return old;}  // 从0x13001涨到0x15001要多两页，只剩一页时整次撤回
        } else if new_end < old_end {
            for va in (new_end..old_end).step_by(4096) {  // 收缩前先确认这批页都属于当前空间，避免释放到一半才报错
                let Ok(mapping) = self.lookup(va) else {return old;};
                if mapping.permissions & 8 == 0 || !pages::owned(mapping.physical, self.owner()) {return old;}
            }
            let mut va = old_end;
            while va > new_end {
                va -= 4096;
                let pa = self.unmap(va).expect("revoke heap page");  // 从高地址向下拆掉整页，新堆尾所在页还有数据就保留
                pages::release(pa, pages::CALLER).expect("release heap page");
            }
        }
        self.heap_end = requested;  // 所有页都处理成功才更新堆尾，保存的是按字节申请的原值
        requested
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_brk_init(handle: *mut c_void, initial: u64) -> i32{
    let _irq = pages::Irq::off();
    unsafe { memory::object(handle) }.and_then(|s| s.init_brk(initial)).map_or_else(|e| e, |_| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_brk(handle: *mut c_void, requested: u64) -> u64{
    let _irq = pages::Irq::off();
    unsafe { memory::object(handle) }.map_or(0, |s| s.set_brk(requested))
}

pub fn practice(){
    let free = pages::free_count();
    unsafe { crate::teaching::run("heap").expect("user heap practice") };  // 用户示例用 sbrk 申请两页，写首尾、归还，再申请检查清零
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB6 practice] PASS heap sbrk free={}", free));
}

pub fn pause(){
    let free = pages::free_count();
    let id = unsafe { crate::teaching::create(c"teaching/pause.elf", &[]) }.expect("pause ELF");
    assert_eq!(crate::task::oslab_task_run_once(), 0);  // 只运行到第一次让出，让内核有机会检查暂停中的用户堆
    let mut space = core::ptr::null_mut();
    assert_eq!(unsafe { crate::task::oslab_task_address_space(id, &mut space) }, 0);
    let end = unsafe { oslab_space_brk(space, 0) };  // 用0查出当前堆尾，最后一个有效字节在它前面
    let mut byte = 0u8;
    assert_eq!(unsafe { memory::oslab_space_copy_in(space, core::ptr::addr_of_mut!(byte).cast(), end - 1, 1) }, 1);
    assert_eq!(byte, 90);  // 90就是暂停之前写入的0x5a
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { crate::task::oslab_task_join(id, &mut status, &mut reason) }, 0);  // join 继续推进暂停的任务，等它读回原值并退出
    assert_eq!((status, reason), (0, 1));
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB6 pause] PASS byte=90 resumed=true free={}", free));
}

pub fn run(){
    let free = pages::free_count();
    unsafe { crate::lab_api::oslab_judge_lab_6_testcase() };
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB6 brk] completed free={}", free));
}

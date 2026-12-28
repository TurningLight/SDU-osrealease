use core::arch::asm;
use crate::{console, lab_api, platform, runtime};

pub const FIRST: u64 = 0x86023000;
pub const SIZE: u64 = 4096;
pub const COUNT: usize = ((platform::RAM_END - FIRST) / SIZE) as usize;  // 可分配页数只算保留区之后的部分，当前配置下共40925页
pub const CALLER: u64 = 1;
pub const TABLE: u64 = 2;
pub const OFFSET: u64 = 0xffffffbf80000000;
//只管理 0x86023000 ~ 0x90000000 之前的普通页。用数组标记空闲、调用者、页表或具体空间
struct Pool {
    owners: [u64; COUNT],  // 下标是页在池中的位置，值为0表示空闲
    next: usize,
    free: usize,
}

static POOL: runtime::KernelCell<Pool> = runtime::KernelCell::new(Pool {
    owners: [0; COUNT], next: 0, free: COUNT,
});

pub struct Irq(u64);

impl Irq {
    pub fn off() -> Self{ let old; unsafe { asm!("csrrci {}, sstatus, 2", out(reg) old) }; Self(old) }
}

impl Drop for Irq {
    fn drop(&mut self){ if self.0 & 2 != 0 { unsafe { asm!("csrsi sstatus, 2") }; } }  // 进入前允许中断才重新打开，嵌套使用也不会提前开中断
}

fn index(pa: u64) -> Result<usize, i32>{
    if pa % SIZE != 0 || !(FIRST..platform::RAM_END).contains(&pa) {return Err(-22);}  // 拒绝保留区、内存末端以外的地址和没有按页对齐的地址
    Ok(((pa - FIRST) / SIZE) as usize)
}

pub fn ptr(pa: u64) -> *mut u8{ pa.wrapping_add(OFFSET) as *mut u8 }
pub fn free_count() -> usize{ let _irq = Irq::off(); POOL.with(|p| p.free) }

pub fn owned(pa: u64, owner: u64) -> bool{
    let Ok(i) = index(pa) else {return false;};
    let _irq = Irq::off();
    POOL.with(|p| p.owners[i] == owner)
}

pub fn alloc(owner: u64) -> Result<u64, i32>{
    let _irq = Irq::off();
    let pa = POOL.with(|p| {
        if p.free == 0 {return Err(-12);}
        for _ in 0..COUNT {
            let i = p.next;
            p.next = (i + 1) % COUNT;  // 查到末尾就回到第0页，下一次从上次停下的位置继续找
            if p.owners[i] == 0 {
                p.owners[i] = owner;
                p.free -= 1;
                return Ok(FIRST + i as u64 * SIZE);
            }
        }
        panic!("page inventory mismatch");
    })?;
    unsafe { ptr(pa).write_bytes(0, SIZE as usize) };  // 交给新使用者前清掉整页，避免读到上个任务留下的数据
    Ok(pa)
}

pub fn contiguous(count: usize, alignment: usize, owner: u64) -> Result<u64, i32>{  // 实验12，设备需要连续物理地址，不能把几张零散空页拼成一段
    if count == 0 || count > COUNT || alignment < 4096 || !alignment.is_power_of_two() {return Err(-22);}
    let _irq = Irq::off();
    let pa = POOL.with(|p| {
        if p.free < count {return Err(-12);}
        let mut i = 0;
        while i + count <= COUNT {
            let address = FIRST + i as u64 * SIZE;
            if address % alignment as u64 != 0 {i += 1; continue;}
            if let Some(j) = p.owners[i..i + count].iter().position(|&v| v != 0) {i += j + 1; continue;}  // 遇到已占用的页，从它后面重新找，跳过所有包含它的候选区间
            p.owners[i..i + count].fill(owner);
            p.free -= count;
            return Ok(address);
        }
        Err(-12)
    })?;
    unsafe { ptr(pa).write_bytes(0, count * 4096) };
    Ok(pa)
}

pub fn release_contiguous(pa: u64, count: usize, owner: u64) -> Result<(), i32>{
    let start = index(pa)?;
    if count == 0 || count > COUNT - start {return Err(-22);}
    let _irq = Irq::off();
    POOL.with(|p| {
        if p.owners[start..start + count].iter().any(|&v| v != owner) {return Err(-22);}  // 先核对整段归属，有一页不匹配就一页也不释放
        p.owners[start..start + count].fill(0);
        p.free += count;
        p.next = start;
        Ok(())
    })
}

pub fn transfer(pa: u64, from: u64, to: u64) -> Result<(), i32>{
    let i = index(pa)?;
    let _irq = Irq::off();
    POOL.with(|p| {
        if p.owners[i] != from {return Err(-22);}  // 只有当前持有者才能把页转交给另一个空间
        p.owners[i] = to;
        Ok(())
    })
}
//分配时清零;
// 转交、释放时核对地址和归属，防止重复释放。
pub fn release(pa: u64, owner: u64) -> Result<(), i32>{
    let i = index(pa)?;
    let _irq = Irq::off();
    POOL.with(|p| {
        if p.owners[i] != owner {return Err(-22);}  // 已经归还的页标记为0，再用原身份释放就会被拒绝
        p.owners[i] = 0;
        p.next = i;  // 下一次优先找刚释放的页，实验5用它验证同一页能换上新代码
        p.free += 1;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_page_alloc(out: *mut u64) -> i32{
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    match alloc(CALLER) {
        Ok(pa) => {unsafe { out.write(pa) }; 0}
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_page_free(pa: u64) -> i32{ release(pa, CALLER).map_or_else(|e| e, |_| 0) }

pub fn run(){
    let _irq = Irq::off();
    assert_eq!(unsafe { crate::teaching_pages::map_pool() }, 0);
    assert_eq!(free_count(), COUNT);
    let _ = console::write_line(format_args!("[LAB4 pages] before free={}", free_count()));
    unsafe { lab_api::oslab_judge_lab_4_group_physical_pages_testcase() };
    unsafe { crate::teaching_pages::try_pages(ptr) };
    assert_eq!(free_count(), COUNT);
    let _ = console::write_line(format_args!("[LAB4 pages] PASS free={} unique exhaustion reuse reservations", free_count()));
}

use alloc::boxed::Box;
use core::{arch::asm, ffi::c_void, ptr};
use crate::{console, lab_api, pages};

pub const USER_START: u64 = 0x10000;
pub const USER_END: u64 = 0x3fffff0000;
const DEVICES: [u64; 2] = [0x101000, 0x10000000];
const PPN: u64 = (1 << 44) - 1;

unsafe extern "C" {
    static __boot_page_tables_start: u8;
}

pub struct Space {
    pub root: u64,  // 一个地址空间一张根页表，同一个虚拟地址可以指向不同物理页
    pub(crate) task_owned: bool,
    pub(crate) heap_base: u64,//每个空间独立保存堆底和堆尾。初始值取最后一个装载段的页对齐末端
    pub(crate) heap_end: u64,  // 实验6，指向堆末端的下一个字节，允许落在一页中间
}

//Sv39 把页内偏移上方的地址分成三段，每段 9 位
fn vpn(va: u64, level: usize) -> usize{ ((va >> (12 + 9 * level)) & 511) as usize }
fn physical(pte: u64) -> u64{ ((pte >> 10) & PPN) << 12 }  // 去掉表项低10位标志，再把物理页号换回页首地址
fn branch(pa: u64) -> u64{ (pa >> 12 << 10) | 1 }
fn valid_page(va: u64) -> bool{ (USER_START..USER_END).contains(&va) && va % 4096 == 0 }
fn permissions(flags: u64) -> bool{ flags & !15 == 0 && flags & 8 != 0 && flags & 7 != 0 && (flags & 2 == 0 || flags & 1 != 0) }
pub fn satp() -> u64{ let v; unsafe { asm!("csrr {}, satp", out(reg) v) }; v }
pub fn switch(value: u64){
    if satp() != value {unsafe { asm!("csrw satp, {}", "sfence.vma zero, zero", in(reg) value) };}  // 切换页表后刷新旧的地址翻译，防止沿用上个空间的映射
}
fn boot_satp() -> u64{ (8 << 60) | ((ptr::addr_of!(__boot_page_tables_start) as u64).wrapping_sub(pages::OFFSET) >> 12) }

fn read(table: u64, slot: usize) -> u64{
    assert!(pages::owned(table, pages::TABLE));
    unsafe { pages::ptr(table).cast::<u64>().add(slot).read_volatile() }
}
fn write(table: u64, slot: usize, value: u64){
    assert!(pages::owned(table, pages::TABLE));
    unsafe { pages::ptr(table).cast::<u64>().add(slot).write_volatile(value) };
}
fn empty(table: u64) -> bool{ (0..512).all(|i| read(table, i) == 0) }

impl Space {
    pub fn owner(&self) -> u64{ self.root + 3 }
    pub fn value(&self) -> u64{ (8 << 60) | (self.root >> 12) }  // 最高4位填8选择 Sv39，其余这里放根页表的物理页号
    fn active(&self) -> bool{ satp() & PPN == self.root >> 12 }
    fn sync(&self){ if self.active() {unsafe { asm!("sfence.vma zero, zero") };} }
    //create 建私有根并继承内核高半区
    pub(crate) fn create() -> Result<Box<Self>, i32>{
        let mut space = Box::new(Self { root: pages::alloc(pages::TABLE)?, task_owned: false, heap_base: 0, heap_end: 0 });
        let boot = ptr::addr_of!(__boot_page_tables_start).cast::<u64>();
        for i in 256..512 {write(space.root, i, unsafe { boot.add(i).read_volatile() });}  // 根表后256项沿用启动映射，换到用户页表后内核仍能运行
        for pa in DEVICES {
            if let Err(e) = space.map_leaf(pa, pa, 6) {
                space.destroy()?;
                return Err(e);
            }
        }
        Ok(space)
    }
    //walk 逐级找表项
    fn walk(&self, va: u64) -> Result<Option<[(u64, usize, u64); 3]>, i32>{
        if !(USER_START..USER_END).contains(&va) {return Err(-22);}
        let mut path = [(0, 0, 0); 3];  // 记下三级表的地址、下标和表项，撤销时可沿原路向上清理
        let mut table = self.root;
        for level in (0..3).rev() {
            let slot = vpn(va, level);
            let pte = read(table, slot);
            if pte & 1 == 0 {return Ok(None);}  // 有效位为0就停止查找，lookup 再把缺失映射报告为 -2
            if level > 0 && pte & 14 != 0 || level == 0 && (pte & 14 == 0 || pte & 6 == 4) {
                return Err(-5);
            }
            path[level] = (table, slot, pte);
            table = physical(pte);
        }
        Ok(Some(path))
    }

    //lookup 加回页内偏移
    pub fn lookup(&self, va: u64) -> Result<lab_api::OslabMapping, i32>{
        let path = self.walk(va)?.ok_or(-2)?;
        let pte = path[0].2;
        Ok(lab_api::OslabMapping {
            physical: physical(pte) | (va & 4095), permissions: (pte >> 1) & 15, page_bytes: 4096,  // 页表只给出页首，低12位决定要访问这一页中的哪个字节
        })
    }
    //按需建中间表，失败就倒序拆掉新表;范围映射失败撤回已分配页
    fn map_leaf(&mut self, va: u64, pa: u64, bits: u64) -> Result<(), i32>{
        if self.walk(va)?.is_some() {return Err(-17);}
        let mut table = self.root;
        let mut made = [(0, 0, 0); 2];  // 三级页表已有根，最多还要新建两张中间表
        let mut count = 0;
        for level in (1..3).rev() {
            let slot = vpn(va, level);
            let pte = read(table, slot);
            if pte & 1 != 0 {
                table = physical(pte);
            } else {
                let child = match pages::alloc(pages::TABLE) {
                    Ok(child) => child,
                    Err(e) => {
                        for &(parent, index, child) in made[..count].iter().rev() {  // 只倒序拆除这次创建的表，原有映射仍能使用
                            write(parent, index, 0);
                            self.sync();
                            pages::release(child, pages::TABLE)?;
                        }
                        return Err(e);
                    }
                };
                write(table, slot, branch(child));
                made[count] = (table, slot, child);
                count += 1;
                table = child;
            }
        }
        write(table, vpn(va, 0), branch(pa) | bits | 64 | if bits & 4 != 0 {128} else {0});
        self.sync();
        Ok(())
    }

    fn map(&mut self, va: u64, pa: u64, flags: u64) -> Result<(), i32>{
        if !valid_page(va) || !permissions(flags) {return Err(-22);}
        pages::transfer(pa, pages::CALLER, self.owner())?;  // 把物理页从调用者转给当前空间，防止同一页被重复认领
        if let Err(e) = self.map_leaf(va, pa, flags << 1) {
            pages::transfer(pa, self.owner(), pages::CALLER)?;  // 映射失败就退回所有权，调用者还可以正常释放
            return Err(e);
        }
        Ok(())
    }

    pub(crate) fn unmap(&mut self, va: u64) -> Result<u64, i32>{
        if !valid_page(va) {return Err(-22);}
        let path = self.walk(va)?.ok_or(-2)?;
        if path[0].2 & 16 == 0 {return Err(-2);}
        let pa = physical(path[0].2);
        if !pages::owned(pa, self.owner()) {return Err(-5);}
        write(path[0].0, path[0].1, 0);
        self.sync();
        for level in 0..2 {
            if !empty(path[level].0) {break;}  // 表里还有别的映射就停，不能把相邻页的路径一起拆掉
            write(path[level + 1].0, path[level + 1].1, 0);
            self.sync();
            pages::release(path[level].0, pages::TABLE)?;
        }
        pages::transfer(pa, self.owner(), pages::CALLER)?;  // 解除映射后由调用者决定重用还是释放这张数据页
        Ok(pa)
    }

    pub(crate) fn zeroed(&mut self, va: u64, count: u64, flags: u64) -> Result<(), i32>{
        if !permissions(flags) {return Err(-22);}
        if count == 0 {return Ok(());}
        let end = count.checked_mul(4096).and_then(|n| va.checked_add(n)).ok_or(-22)?;
        if !valid_page(va) || end > USER_END {return Err(-22);}
        for addr in (va..end).step_by(4096) {  // 先排查整个区间有没有地址冲突，避免覆盖原有页面
            if self.walk(addr)?.is_some() {return Err(-17);}
        }
        for addr in (va..end).step_by(4096) {
            let result = match pages::alloc(pages::CALLER) {
                Ok(pa) => {
                    if let Err(e) = self.map(addr, pa, flags) {
                        pages::release(pa, pages::CALLER)?;
                        Err(e)
                    } else {Ok(())}
                }
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                let mut old = addr;
                while old > va {  // 实验6，扩堆时内存不够就退回起点，逐页撤销本次已成功的部分
                    old -= 4096;
                    let pa = self.unmap(old)?;
                    pages::release(pa, pages::CALLER)?;
                }
                return Err(e);
            }
        }
        Ok(())
    }

    //撤销映射时清理空表，销毁时递归归还用户页和页表，拒绝销毁正在使用的空间
    fn reclaim(&self, table: u64, level: usize){
        for i in 0..if level == 2 {256} else {512} {  // 根表只回收低半区，高半区是各空间共用的内核映射
            let pte = read(table, i);
            if pte & 1 == 0 {continue;}
            let pa = physical(pte);
            if pte & 14 == 0 {
                assert!(level > 0);
                self.reclaim(pa, level - 1);
                pages::release(pa, pages::TABLE).expect("release page table");
            } else if pte & 16 != 0 {
                pages::release(pa, self.owner()).expect("release user page");
            } else {
                assert!(DEVICES.contains(&pa));
            }
            write(table, i, 0);
        }
    }

    pub(crate) fn destroy(&mut self) -> Result<(), i32>{
        if self.active() {return Err(-16);}  // 正在使用的页表不能拆，否则下一次取指就可能找不到地址
        self.reclaim(self.root, 2);
        pages::release(self.root, pages::TABLE)
    }

    //先逐页检查整段范围、归属和读写权限，再按页边界分段复制
    pub fn validate(&self, va: u64, len: u64, to_user: bool) -> Result<(), i32>{
        if len > i64::MAX as u64 {return Err(-75);}
        if len == 0 {return Ok(());}
        let end = va.checked_add(len).ok_or(-75)?;  // 地址加长度超出整数范围返回 -75，避免绕回低地址
        if va < USER_START || end > USER_END {return Err(-14);}
        let need = if to_user {10} else {9};  // 写入用户空间要求用户位和写权限，读出则要求用户位和读权限
        for addr in ((va & !4095)..end).step_by(4096) {
            let m = self.lookup(addr).map_err(|_| -14)?;
            if m.permissions & need != need || !pages::owned(m.physical, self.owner()) {return Err(-14);}
        }
        Ok(())
    }

    pub(crate) unsafe fn copy(&self, buffer: *mut u8, va: u64, len: u64, to_user: bool) -> Result<i64, i32>{
        self.validate(va, len, to_user)?;  // 任何一页不合法都在复制前返回，第一段也不会被改写
        if len != 0 && buffer.is_null() {return Err(-22);}
        let mut done = 0;
        while done < len {
            let m = self.lookup(va + done)?;
            let n = (len - done).min(4096 - (m.physical & 4095));  // 本轮最多复制到页尾，下一页要重新翻译，物理地址不一定相邻
            let data = pages::ptr(m.physical);
            unsafe {
                if to_user {ptr::copy(buffer.add(done as usize), data, n as usize);}
                else {ptr::copy(data, buffer.add(done as usize), n as usize);}
            }
            done += n;
        }
        Ok(len as i64)
    }

    pub(crate) fn map_data(&mut self, va: u64, flags: u64, data: &[u8]) -> Result<(), i32>{
        if data.len() > 4096 {return Err(-22);}
        let pa = pages::alloc(pages::CALLER)?;
        unsafe { ptr::copy_nonoverlapping(data.as_ptr(), pages::ptr(pa), data.len()) };  // ELF 只复制文件中实际存在的字节，零页剩余部分自然保持为0
        if let Err(e) = self.map(va, pa, flags) {
            pages::release(pa, pages::CALLER)?;
            return Err(e);
        }
        Ok(())
    }
}

pub(crate) unsafe fn object<'a>(handle: *mut c_void) -> Result<&'a mut Space, i32>{
    if handle.is_null() || (handle as usize) % core::mem::align_of::<Space>() != 0 {return Err(-22);}
    Ok(unsafe { &mut *handle.cast::<Space>() })
}

unsafe fn apply(handle: *mut c_void, action: impl FnOnce(&mut Space) -> Result<(), i32>) -> i32{
    let _irq = pages::Irq::off();
    unsafe { object(handle) }.and_then(action).map_or_else(|e| e, |_| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_create(out: *mut *mut c_void) -> i32{
    let _irq = pages::Irq::off();
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    match Space::create() {
        Ok(space) => {unsafe { out.write(Box::into_raw(space).cast()) }; 0}  // 地址空间建好后才写回句柄，失败不动输出参数
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_map(handle: *mut c_void, va: u64, pa: u64, flags: u64) -> i32{
    unsafe { apply(handle, |s| s.map(va, pa, flags)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_unmap(handle: *mut c_void, va: u64, out: *mut u64) -> i32{
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    unsafe { apply(handle, |s| {let pa = s.unmap(va)?; out.write(pa); Ok(())}) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_lookup(handle: *mut c_void, va: u64, out: *mut lab_api::OslabMapping) -> i32{
    if out.is_null() || (out as usize) % 8 != 0 {return -22;}
    unsafe { apply(handle, |s| {let m = s.lookup(va)?; out.write(m); Ok(())}) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_map_zeroed_range(handle: *mut c_void, va: u64, count: u64, flags: u64) -> i32{
    unsafe { apply(handle, |s| s.zeroed(va, count, flags)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_copy_in(handle: *mut c_void, out: *mut c_void, va: u64, len: u64) -> i64{
    let _irq = pages::Irq::off();
    unsafe { object(handle).and_then(|s| s.copy(out.cast(), va, len, false)) }.unwrap_or_else(i64::from)  // copy_in 从用户地址读入内核缓冲区
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_copy_out(handle: *mut c_void, va: u64, src: *const c_void, len: u64) -> i64{
    let _irq = pages::Irq::off();
    unsafe { object(handle).and_then(|s| s.copy(src.cast_mut().cast(), va, len, true)) }.unwrap_or_else(i64::from)  // copy_out 把内核数据写到用户地址，只读页会被拒绝
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_activate(handle: *mut c_void) -> i32{
    let _irq = pages::Irq::off();
    let value = if handle.is_null() {boot_satp()} else {  // 空句柄表示切回启动页表
        match unsafe { object(handle) } {Ok(s) => s.value(), Err(e) => return e}
    };
    switch(value);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_space_destroy(handle: *mut c_void) -> i32{
    let rc = unsafe { apply(handle, |s| if s.task_owned {Err(-1)} else {s.destroy()}) };  // 任务持有的地址空间由任务回收，外部不能提前销毁
    if rc == 0 {unsafe { drop(Box::from_raw(handle.cast::<Space>())) };}
    rc
}

pub fn run(){
    let before = pages::free_count();
    unsafe { lab_api::oslab_judge_lab_4_group_sv39_testcase() };
    assert_eq!(pages::free_count(), before);
    let _ = console::write_line(format_args!("[LAB4 Sv39] completed free={}", before));
}

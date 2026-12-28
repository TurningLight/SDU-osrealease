use core::{ffi::c_void, ptr};
use crate::{lab_api::{OslabVgpuDmaOps as Ops, OslabVgpuLease as Lease}, pages, runtime};

const OWNER: u64 = 4;
static CONTEXT: u8 = 0;

#[derive(Clone, Copy)]
struct Area {
    cookie: usize,  // 实验12，给每次分配单独编号，地址再次使用也能识别旧租约
    physical: u64,
    bytes: usize,
    pins: u32,  // 记录这段内存还有多少次借用未归还
}

struct Areas {
    next: usize,
    slots: [Option<Area>; 64],
}

static AREAS: runtime::KernelCell<Areas> = runtime::KernelCell::new(Areas { next: 1, slots: [None; 64] });

fn context() -> *mut c_void{ ptr::addr_of!(CONTEXT).cast_mut().cast() }
fn valid<T>(p: *const T) -> bool{ !p.is_null() && p as usize % core::mem::align_of::<T>() == 0 }

impl Areas {
    fn index(&self, lease: &Lease) -> Option<usize>{
        if lease.owner != context() {return None;}
        self.slots.iter().position(|area| area.is_some_and(|a| {
            a.cookie == lease.cookie as usize && a.physical == lease.gpa  // 编号、物理地址、内核地址和字节数都要与登记信息相符
                && pages::ptr(a.physical).cast::<c_void>() == lease.cpu && a.bytes == lease.bytes
        }))
    }
}

unsafe extern "C" fn allocate(ctx: *mut c_void, bytes: usize, alignment: usize, out: *mut Lease) -> bool{
    let _irq = pages::Irq::off();
    if ctx != context() || !valid(out) || bytes == 0 || alignment < 4096 || !alignment.is_power_of_two() {return false;}
    let Some(rounded) = bytes.checked_add(4095) else {return false;};
    let count = rounded / 4096;  // 分配向上凑整页，租约的有效长度仍按原请求计算
    AREAS.with(|areas| {
        let Some(slot) = areas.slots.iter().position(Option::is_none) else {return false;};
        let Some(next) = areas.next.checked_add(1) else {return false;};
        let Ok(physical) = pages::contiguous(count, alignment, OWNER) else {return false;};  // 给设备分配一段起点对齐且物理地址连续的内存
        let cookie = areas.next;
        areas.next = next;
        areas.slots[slot] = Some(Area { cookie, physical, bytes, pins: 0 });
        unsafe { out.write(Lease { owner: context(), cookie: cookie as *mut c_void, cpu: pages::ptr(physical).cast(), bytes, gpa: physical }) };  // cpu 是内核可访问的地址，gpa 是交给虚拟设备的物理地址
        true
    })
}

unsafe extern "C" fn pin(ctx: *mut c_void, lease: *mut Lease) -> bool{
    let _irq = pages::Irq::off();
    if ctx != context() || !valid(lease) {return false;}
    AREAS.with(|areas| {
        let Some(i) = areas.index(unsafe { &*lease }) else {return false;};
        let area = areas.slots[i].as_mut().unwrap();
        let Some(pins) = area.pins.checked_add(1) else {return false;};  // 开始借用时计数加一，防止计数溢出绕回0
        area.pins = pins;
        true
    })
}

unsafe extern "C" fn unpin(ctx: *mut c_void, lease: *mut Lease){
    let _irq = pages::Irq::off();
    if ctx != context() || !valid(lease) {return;}
    AREAS.with(|areas| {
        if let Some(i) = areas.index(unsafe { &*lease }) {
            let area = areas.slots[i].as_mut().unwrap();
            area.pins = area.pins.saturating_sub(1);  // 归还一次借用，最低为0
        }
    });
}

unsafe extern "C" fn gpa(ctx: *mut c_void, lease: *const Lease, offset: usize, bytes: usize, out: *mut u64) -> bool{
    let _irq = pages::Irq::off();
    if ctx != context() || !valid(lease) || !valid(out) || bytes == 0 {return false;}
    let Some(end) = offset.checked_add(bytes) else {return false;};  // 先排除偏移加长度溢出，再核对有没有超出有效范围
    AREAS.with(|areas| {
        let Some(i) = areas.index(unsafe { &*lease }) else {return false;};
        let area = areas.slots[i].unwrap();
        if end > area.bytes {return false;}  // 最后一页补齐的空间也不能当作有效数据交给设备
        unsafe { out.write(area.physical + offset as u64) };
        true
    })
}

unsafe extern "C" fn release(ctx: *mut c_void, lease: *mut Lease) -> bool{
    let _irq = pages::Irq::off();
    if ctx != context() || !valid(lease) {return false;}
    AREAS.with(|areas| {
        let Some(i) = areas.index(unsafe { &*lease }) else {return false;};
        let area = areas.slots[i].unwrap();
        if area.pins != 0 {return false;}  // 只要还有设备在借用就不能释放，否则设备可能写到别人的内存
        if pages::release_contiguous(area.physical, area.bytes.div_ceil(4096), OWNER).is_err() {return false;}
        areas.slots[i] = None;  // 物理页归还后删除登记，重复释放同一份租约会被拒绝
        unsafe { lease.write(Lease { owner: ptr::null_mut(), cookie: ptr::null_mut(), cpu: ptr::null_mut(), bytes: 0, gpa: 0 }) };
        true
    })
}

unsafe extern "C" fn yield_now(_: *mut c_void){ core::hint::spin_loop(); }

static OPS: Ops = Ops { allocate, pin, unpin, gpa, release, yield_now };  // 通过这张函数表把分配、借用、地址换算和释放接口交给驱动

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oslab_dma_ops(out: *mut *mut c_void) -> *const Ops{
    if !valid(out) {return ptr::null();}
    unsafe { out.write(context()) };
    ptr::addr_of!(OPS)
}

pub fn clean() -> bool{ AREAS.with(|a| a.slots.iter().all(Option::is_none)) }

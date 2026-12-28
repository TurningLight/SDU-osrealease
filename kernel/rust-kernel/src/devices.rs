use core::{arch::asm, ptr, sync::atomic::{AtomicUsize, Ordering}};
use crate::{console, pages};

pub const BASE: usize = 0xffffffd000000000;  // 把设备寄存器放在内核高半区，用户程序只能通过系统调用请求操作
static GPU: AtomicUsize = AtomicUsize::new(0);

#[repr(C, align(4096))]
struct Table([u64; 512]);

static mut LEVEL1: Table = Table([0; 512]);
static mut LEVEL0: Table = Table([0; 512]);

unsafe extern "C" {
    static __boot_page_tables_start: u8;
}

pub fn window(index: usize) -> *mut u32{ (BASE + index * 4096) as *mut u32 }
pub fn read(index: usize, offset: usize) -> u32{ unsafe { window(index).add(offset / 4).read_volatile() } }

pub fn init(){
    let _irq = pages::Irq::off();
    let root = ptr::addr_of!(__boot_page_tables_start).cast_mut().cast::<u64>();
    let upper = ptr::addr_of_mut!(LEVEL1).cast::<u64>();
    let lower = ptr::addr_of_mut!(LEVEL0).cast::<u64>();
    let slot = (BASE >> 30) & 511;
    unsafe {
        assert_eq!(root.add(slot).read_volatile(), 0);
        for i in 0..8 {  // 八个 VirtIO 设备窗口各占一页，读写对应地址就能访问寄存器
            lower.add(i).write_volatile(((0x10001000u64 + i as u64 * 4096) >> 12 << 10) | 0xc7);
        }
        upper.write_volatile(((lower as u64).wrapping_sub(pages::OFFSET) >> 12 << 10) | 1);
        root.add(slot).write_volatile(((upper as u64).wrapping_sub(pages::OFFSET) >> 12 << 10) | 1);
        asm!("fence rw, rw", "sfence.vma zero, zero");  // 刷新地址翻译之后再访问刚映射的设备
    }
    for i in 0..8 {
        if read(i, 0) == 0x74726976 && read(i, 4) == 2 {  // 检查 VirtIO 标识和版本，跳过不兼容的窗口
            let kind = read(i, 8);
            if kind == 16 {GPU.store(window(i) as usize, Ordering::Relaxed);}  // 类型16是显卡，记下它的寄存器地址供 GPU 驱动使用
            if kind != 0 {let _ = console::write_line(format_args!("[LAB12 device] slot={} id={}", i, kind));}
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_gpu_mmio() -> *mut u32{ GPU.load(Ordering::Relaxed) as *mut u32 }

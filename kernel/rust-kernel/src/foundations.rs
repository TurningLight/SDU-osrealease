use alloc::{boxed::Box, vec::Vec};
use core::alloc::Layout;
use core::ffi::CStr;
use core::ptr::{read_volatile, write_volatile};
use crate::{console, heap, lab_api, platform, runtime, sbi};

unsafe extern "C" {
    fn oslab_linking_external_add(value: u64) -> u64;
    fn oslab_linking_external_callback(value: u64, callback: extern "C" fn(u64) -> u64) -> u64;
    static __kernel_image_start: u8;
    static __kernel_image_end: u8;
    static __kernel_stack_start: u8;
    static __kernel_stack_end: u8;
    static __kernel_heap_start: u8;
    static __kernel_heap_reserved_end: u8;
    static __boot_page_tables_start: u8;
    static __boot_page_tables_end: u8;
    static __ramdisk_start: u8;
    static __ramdisk_end: u8;
    static __testcase_api_start: u8;
    static __testcase_api_end: u8;
    static __testcase_elf_start: u8;
    static __testcase_elf_end: u8;
}

static CALLBACK: runtime::KernelCell<(u64, u64, u64)> = runtime::KernelCell::new((0, 0, 0));  // 依次记录回调次数、收到的参数和返回值，方便和预测值逐项核对

extern "C" fn triple(value: u64) -> u64 {
    let result = value.wrapping_mul(3);
    CALLBACK.with(|zxd| *zxd = (zxd.0 + 1, value, result));
    result
}
/*
声明 C 调用接口，把 Rust函数 triple的地址交给外部函数。直接调用算x+5，回调链先加1、乘3、再加2
*/

fn linking(){
    for x in [7u64, 9] {
        CALLBACK.with(|state| *state = (0, 0, 0));  // 每轮先清零，防止把上一次的回调也算进来
        let predicted = (x + 5, (x + 1) * 3 + 2);
        let _ = console::write_line(format_args!(
            "[LAB2 linking] predict x={} direct={} callback={} calls=1", x, predicted.0, predicted.1
        ));
        let direct = unsafe { oslab_linking_external_add(x) };
        let callback = unsafe { oslab_linking_external_callback(x, triple) };  // 传入函数地址，外部代码加1后再回到 Rust 做乘法
        let state = CALLBACK.with(|state| *state);
        let _ = console::write_line(format_args!(
            "[LAB2 linking] actual x={} direct={} callback={} calls={} input={} returned={}",
            x, direct, callback, state.0, state.1, state.2
        ));
        assert_eq!((direct, callback), predicted);
        assert_eq!(state, (1, x + 1, (x + 1) * 3));
    }
    let _ = console::write_line(format_args!("[LAB2 linking] PASS"));
}

fn kernel_heap(){
    assert_eq!(heap::usable_bytes(), 16 * 1024 * 1024);
    let layout = Layout::from_size_align(32, 16).expect("heap layout"); //调用课程堆，申请32字节并检查16字节对齐，写读、释放，再试堆对象和不支持的8192对齐请求
    for round in 1..=2 {
        let block = heap::fallible_allocate(layout).expect("heap allocation");
        assert_eq!(block.as_ptr() as usize % 16, 0);
        let last = unsafe {
            write_volatile(block.as_ptr().add(31), 90);  // 下标31是这次申请的最后一字节，用它检查整块内存能否写到末端
            read_volatile(block.as_ptr().add(31))
        };
        assert_eq!(last, 90);
        let _ = console::write_line(format_args!(
            "[LAB2 heap] round={} bytes=32 alignment=16 address={:#x} last={}",
            round, block.as_ptr() as usize, last
        ));
        unsafe { heap::deallocate(block, layout) };  // 先保存读回值再释放，后面打印的 last 不需要再访问旧地址
        let _ = console::write_line(format_args!("[LAB2 heap] freed round={} saved={}", round, last));
    }
    let boxed = Box::new(90u8);
    let mut values = Vec::new();
    values.try_reserve_exact(4).expect("vector allocation");
    values.extend_from_slice(&[7u64, 9, 12, 14]);
    assert_eq!(*boxed, 90);
    assert_eq!(values.iter().sum::<u64>(), 42);
    assert!(heap::fallible_allocate(Layout::from_size_align(16, 8192).unwrap()).is_err());
    let _ = console::write_line(format_args!(
        "[LAB2 heap] Box={} address={:#x} Vec.len={} sum=42 total={} rejected=8192",
        *boxed, &*boxed as *const u8 as usize, values.len(), heap::usable_bytes()
    ));
    drop(values);
    drop(boxed);
    let _ = console::write_line(format_args!("[LAB2 heap] PASS"));
}

fn page_kind(address: u64, free: u64) -> &'static str{
    if address % 4096 != 0 {return "unaligned";}
    if address < platform::RAM_BASE || address > platform::RAM_END - 4096 {return "outside";}
    if address < free {"reserved"} else {"free"}
}
//内存布局检查，顺着平台区域逐段检查相邻边界，验证末端、越界、未对齐和首个可用页0x86023000
fn memory_layout(){
    let bounds = [
        core::ptr::addr_of!(__kernel_image_start), core::ptr::addr_of!(__kernel_image_end),
        core::ptr::addr_of!(__kernel_stack_start), core::ptr::addr_of!(__kernel_stack_end),
        core::ptr::addr_of!(__kernel_heap_start), core::ptr::addr_of!(__kernel_heap_reserved_end),
        core::ptr::addr_of!(__boot_page_tables_start), core::ptr::addr_of!(__boot_page_tables_end),
        core::ptr::addr_of!(__ramdisk_start), core::ptr::addr_of!(__ramdisk_end),
        core::ptr::addr_of!(__testcase_api_start), core::ptr::addr_of!(__testcase_api_end),
        core::ptr::addr_of!(__testcase_elf_start), core::ptr::addr_of!(__testcase_elf_end),
    ];
    let b = bounds.map(|p| (p as u64).checked_sub(0xffffffbf80000000).expect("high-half address"));  // 链接符号给的是高半区虚拟地址，减去映射偏移才好和物理内存比较
    let regions = [
        (platform::RAM_BASE, b[0]), (b[0], b[1]), (b[1], b[2]), (b[2], b[3]),
        (b[3], b[4]), (b[4], b[5]), (b[5], b[6]), (b[6], b[7]),
        (b[8], b[9]), (b[10], b[11]), (b[12], b[13]),
    ];
    let mut end = platform::RAM_BASE;
    let mut reserved = 0;
    for (start, next) in regions {
        assert_eq!(start, end);
        assert!(start < next && next <= platform::RAM_END);
        assert_eq!((start % 4096, next % 4096), (0, 0));
        reserved += (next - start) / 4096;  // 每段只算到末端之前，按每页4096字节累加保留页数
        end = next;
    }
    let total = platform::RAM_SIZE / 4096;
    let free = (platform::RAM_END - end) / 4096;  // 最后一个保留区之后才是实验4可以分配的页池
    assert_eq!(end, 0x86023000);
    assert_eq!((total, reserved, free), (65536, 24611, 40925));
    let _ = console::write_line(format_args!(
        "[LAB2 platform] RAM={:#x}..{:#x} UART={:#x} timebase={}Hz",
        platform::RAM_BASE, platform::RAM_END, platform::UART0_BASE, platform::TIMEBASE_FREQUENCY_HZ
    ));
    let _ = console::write_line(format_args!(
        "[LAB2 platform] regions=11 total={} reserved={} free={} pool={:#x}..{:#x}",
        total, reserved, free, end, platform::RAM_END
    ));
    for (address, expected) in [
        (0x80000000, "reserved"), (0x7ffff000, "outside"), (0x90000000, "outside"),
        (0x86022000, "reserved"), (0x86023000, "free"), (0x8ffff000, "free"),
        (0x86023001, "unaligned"),
    ] {
        let kind = page_kind(address, end);
        assert_eq!(kind, expected);
        let _ = console::write_line(format_args!("[LAB2 platform] address={:#x} kind={}", address, kind));
    }
    let _ = console::write_line(format_args!("[LAB2 platform] PASS"));
}

/*
枚举名称，按名称复制，检查末尾哨兵，再分别制造容量不足和名称不存在。
*/
fn course_input(){
    let count = unsafe { lab_api::oslab_course_input_count() };
    assert!(count > 0);
    let mut total = 0usize;
    for index in 0..count {
        let entry = unsafe { lab_api::oslab_course_input_name(index) };
        assert!(!entry.is_null());
        assert!(!unsafe { CStr::from_ptr(entry) }.to_bytes().is_empty());
        total = total.checked_add(unsafe { lab_api::oslab_course_input_size(index) }).expect("input total");
    }
    let name = unsafe { lab_api::oslab_course_input_name(0) };
    let bytes = unsafe { lab_api::oslab_course_input_size(0) };
    assert!(!name.is_null() && bytes > 0);
    let text = unsafe { CStr::from_ptr(name) }.to_str().expect("input name");
    let mut data = Vec::new();
    data.try_reserve_exact(bytes.checked_add(1).expect("input length")).expect("input allocation");
    data.resize(bytes + 1, 0xa5u8);  // 多留一字节填入0xa5，复制后它仍在就说明没有多写一字节
    let copied = unsafe { lab_api::oslab_course_input_copy(name, data.as_mut_ptr().cast(), bytes) };
    assert_eq!(copied, bytes as i64);
    assert_eq!(data[bytes], 0xa5);
    let checksum: u64 = data[..bytes].iter().map(|&byte| u64::from(byte)).sum();
    let original = data.clone();  // 留一份原文，下面故意传入短缓冲和不存在的名字，失败后逐字节比较
    let short = unsafe { lab_api::oslab_course_input_copy(name, data.as_mut_ptr().cast(), bytes - 1) };
    assert_eq!(short, -1);
    assert_eq!(data, original);
    let missing = unsafe {
        lab_api::oslab_course_input_copy(c"lab2/nonexistent-input".as_ptr(), data.as_mut_ptr().cast(), bytes)
    };
    assert_eq!(missing, -1);
    assert_eq!(data, original);
    assert!(unsafe { lab_api::oslab_course_input_name(count) }.is_null());
    let _ = console::write_line(format_args!(
        "[LAB2 input] count={} enumerated={} total={} name={} bytes={} copied={} checksum={} short={} missing={} preserved=true guard=true",
        count, count, total, text, bytes, copied, checksum, short, missing
    ));
    let _ = console::write_line(format_args!("[LAB2 input] PASS"));
}

fn supervisor_state() -> (u64, u64){
    let status;
    let enabled;
    unsafe {
        core::arch::asm!("csrr {}, sstatus", out(reg) status, options(nomem, nostack));
        core::arch::asm!("csrr {}, sie", out(reg) enabled, options(nomem, nostack));
    }
    (status, enabled)
}

fn firmware(){
    let before = supervisor_state();
    assert_eq!((before.0 & 2, before.1), (0, 0));
    let version = sbi::oslab_sbi_base_get_spec_version();
    assert_eq!(version.error, sbi::SBI_SUCCESS);
    let _ = console::write_line(format_args!(
        "[LAB2 sbi] version={}.{} error={}", (version.value >> 24) & 0x7f,
        version.value & 0xffffff, version.error
    ));
    /*
    读取中断状态，查 SBI 版本和扩展↑ 设置时钟再撤销↓
    */
    for (name, extension) in [("TIME", sbi::SBI_EID_TIME), ("SRST", sbi::SBI_EID_SRST)] {
        let result = sbi::oslab_sbi_base_probe_extension(extension);  // TIME 用来约定时钟中断，SRST 用来重启或关机
        assert_eq!(result.error, sbi::SBI_SUCCESS);
        assert_ne!(result.value, 0);
        let _ = console::write_line(format_args!(
            "[LAB2 sbi] extension={} error={} available={}", name, result.error, result.value
        ));
    }
    let now: u64;
    unsafe { core::arch::asm!("rdtime {}", out(reg) now, options(nomem, nostack)) };
    let deadline = now.checked_add(platform::TIMEBASE_FREQUENCY_HZ / 1000).expect("timer deadline");  // 平台每秒计时一千万次，往后加10000就是约1毫秒
    let set = sbi::oslab_sbi_time_set_timer(deadline);
    let cancel = sbi::oslab_sbi_time_set_timer(u64::MAX);  // 把截止时间推到最大值，撤销刚才的定时请求
    assert_eq!(set.error, sbi::SBI_SUCCESS);
    assert_eq!(cancel.error, sbi::SBI_SUCCESS);
    let after = supervisor_state();
    assert_eq!((after.0 & 2, after.1), (before.0 & 2, before.1));
    let _ = console::write_line(format_args!(
        "[LAB2 sbi] now={} deadline={} delta={} set={} cancel={} interrupts=off preserved=true",
        now, deadline, deadline - now, set.error, cancel.error
    ));
    let _ = console::write_line(format_args!("[LAB2 sbi] PASS"));
}

pub fn run(){
    linking();
    kernel_heap();
    memory_layout();
    course_input();
    firmware();
    unsafe { lab_api::oslab_judge_lab_2_testcase() };
    let _ = console::write_line(format_args!("[LAB2 foundations] PASS"));
}

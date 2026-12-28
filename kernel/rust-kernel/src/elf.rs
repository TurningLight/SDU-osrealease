use alloc::{boxed::Box, vec::Vec};
use crate::{abi, memory::Space};

pub struct Segment {
    pub offset: usize,
    pub file_bytes: usize,
    pub address: u64,
    pub end: u64,
    pub flags: u64,
}

pub struct Image {
    pub entry: u64,
    pub segments: Vec<Segment>,
}

pub struct Program {
    pub space: Box<Space>,
    pub entry: u64,  // 首次进入用户态时把这个虚拟地址写入 sepc
    pub sp: u64,
    pub argc: u64,
}

fn u16_at(b: &[u8], p: usize) -> u16{ u16::from_le_bytes(b[p..p + 2].try_into().unwrap()) }  // 按字节拼成小端整数，文件缓冲区从奇地址开始也能解析
fn u32_at(b: &[u8], p: usize) -> u32 { u32::from_le_bytes(b[p..p + 4].try_into().unwrap()) }
fn u64_at(b: &[u8], p: usize) -> u64{ u64::from_le_bytes(b[p..p + 8].try_into().unwrap()) }
//parse按小端读ELF64和程序头，检查RISC-V机器号、长度、溢出、段重叠、权限和入口
pub fn parse(file: &[u8]) -> Result<Image, i32>{
    if file.len() < 64 || &file[..7] != b"\x7fELF\x02\x01\x01"
        || u16_at(file, 16) != 2 || u16_at(file, 18) != 243 || u32_at(file, 20) != 1
        || u16_at(file, 52) != 64 || u16_at(file, 54) != 56 {
        return Err(-8);
    }
    let entry = u64_at(file, 24);
    let start = u64_at(file, 32);
    let count = u16_at(file, 56) as u64;
    if !(1..=16).contains(&count) || start < 64 {return Err(-8);}
    let end = start.checked_add(count * 56).ok_or(-8)?;  // 先算出程序头表末端，防止起始偏移加长度绕回文件开头
    if end > file.len() as u64 {return Err(-8);}
    let mut segments: Vec<Segment> = Vec::new();
    for header in file[start as usize..end as usize].chunks_exact(56) {
        match u32_at(header, 0) {
            0 | 6 | 0x6474e551 => continue,
            1 => {}  // 类型1才描述要装进内存的段，其他类型按规则跳过或拒绝
            _ => return Err(-8),
        }
        //按装载段工作，所以缺少节表仍可装载
        let flags = match u32_at(header, 4) {4 => 9, 5 => 13, 6 => 11, _ => return Err(-8)};  // 只接受只读、读执行、读写三种组合，映射时加上用户访问位
        let offset = u64_at(header, 8);
        let address = u64_at(header, 16);
        let file_bytes = u64_at(header, 32);
        let memory_bytes = u64_at(header, 40);
        let align = u64_at(header, 48);
        if memory_bytes == 0 || file_bytes > memory_bytes
            || offset.checked_add(file_bytes).ok_or(-8)? > file.len() as u64 {
            return Err(-8);
        }
        let end = address.checked_add(memory_bytes).ok_or(-8)?;
        if address < crate::memory::USER_START || address % 4096 != 0 || end > abi::BRK_MAXIMUM
            || align > 1 && (!align.is_power_of_two() || address % align != offset % align) {
            return Err(-8);
        }
        let end = (end + 4095) & !4095;  // 末页只占一部分也按整页检查，避免两个段共用同一页
        if [crate::platform::RTC_BASE, crate::platform::UART0_BASE].iter().any(|p| (address..end).contains(p))
            || segments.last().is_some_and(|previous| previous.end > address) {
            return Err(-8);
        }
        segments.push(Segment { offset: offset as usize, file_bytes: file_bytes as usize, address, end, flags });
    }
    //拒绝不支持的动态链接等类型
    if entry % 2 != 0 || !segments.iter().any(|s| s.flags == 13 && (s.address..s.address + s.file_bytes as u64).contains(&entry)) {  // 入口必须落在可执行段有文件内容的部分，不能跳到补零区
        return Err(-8);
    }
    Ok(Image { entry, segments })
}

//load 按页把文件内容复制进新分配的零页，余下的 BSS 和页尾保持零
pub fn load(file: &[u8]) -> Result<Program, i32>{
    let image = parse(file)?;
    let mut space = Space::create()?;
    let sp = abi::USER_STACK_TOP - 32;
    let result = (|| {
        for segment in &image.segments {
            for address in (segment.address..segment.end).step_by(4096) {
                let offset = (address - segment.address) as usize;
                let size = segment.file_bytes.saturating_sub(offset).min(4096);  // 这一页最多取4096字节，文件内容用完以后只申请零页
                let bytes = if size == 0 {&[]} else {&file[segment.offset + offset..segment.offset + offset + size]};
                space.map_data(address, segment.flags, bytes)?;  // 每页沿用当前段的权限，代码页允许执行，数据页不能执行
            }
        }
        //建立 16 页用户栈
        space.zeroed(abi::USER_STACK_TOP - abi::USER_STACK_SIZE as u64, 16, 11)?;
        unsafe { space.copy([0u8; 32].as_ptr().cast_mut(), sp, 32, true)? };  // 没有参数时，栈顶给参数个数和结束指针等预留的位置全部填零
        space.init_brk(image.segments.last().unwrap().end)?;  // 实验6，用最后一个装载段向上对齐的末端作为堆起点
        Ok(())
    })();
    if let Err(e) = result {
        space.destroy().expect("rollback ELF space");  // 代码、数据或栈没装完就撤销整个新空间，连页表也一并归还
        return Err(e);
    }
    space.task_owned = true;  // 全部就绪才移交给任务，原文件缓冲区以后可以重用
    Ok(Program { space, entry: image.entry, sp, argc: 0 })
}

impl Program {
    pub fn release(mut self){ self.space.destroy().expect("release ELF space"); }
}

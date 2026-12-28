use alloc::{vec, vec::Vec};
use crate::{abi, elf::Program, lab_api::OslabArgument};

pub unsafe fn read(count: u64, arguments: *const OslabArgument) -> Result<Vec<Vec<u8>>, i32>{
    if !(1..=32).contains(&count) || arguments.is_null() || (arguments as usize) % 8 != 0 {return Err(-22);}
    let mut args = Vec::new();
    let mut total = 0;
    for argument in unsafe { core::slice::from_raw_parts(arguments, count as usize) } {
        if argument.length > 255 || argument.length != 0 && argument.bytes.is_null() {return Err(-22);}
        let bytes = if argument.length == 0 {&[]} else {unsafe { core::slice::from_raw_parts(argument.bytes, argument.length as usize) }};
        if bytes.contains(&0) || core::str::from_utf8(bytes).is_err() {return Err(-22);}  // 内嵌零会让用户程序提前读到字符串结尾
        total += bytes.len() + 1;  // 每个参数还要给末尾的零留一字节，合计不能超过4096
        if total > 4096 {return Err(-22);}
        args.push(bytes.to_vec());
    }
    Ok(args)
}

pub fn install(program: &mut Program, args: &[Vec<u8>]) -> Result<(), i32>{
    let words = (args.len() + 3) * 8;
    let size = words + args.iter().map(|a| a.len() + 1).sum::<usize>();
    let sp = (abi::USER_STACK_TOP - size as u64) & !15;  // 栈从高地址向下放参数，按调用约定把栈顶对齐到16字节
    let length = (abi::USER_STACK_TOP - sp) as usize;
    if length > 8192 {return Err(-22);}
    let mut frame = vec![0u8; length];
    frame[..8].copy_from_slice(&(args.len() as u64).to_le_bytes());  // 栈顶第一个八字节放 argc，后面依次放 argv 指针
    let mut cursor = words;
    for (i, arg) in args.iter().enumerate() {
        frame[(i + 1) * 8..(i + 2) * 8].copy_from_slice(&(sp + cursor as u64).to_le_bytes());  // 指针必须指向子任务栈里的字符串，不能把内核地址传给用户
        frame[cursor..cursor + arg.len()].copy_from_slice(arg);
        cursor += arg.len() + 1;
    }
    unsafe { program.space.copy(frame.as_mut_ptr(), sp, length as u64, true)? };  // 字符串和指针表一起写入子任务自己的地址空间
    program.sp = sp;
    program.argc = args.len() as u64;
    Ok(())
}

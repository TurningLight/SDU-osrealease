use alloc::{vec, vec::Vec};
use core::ptr;
use crate::{console, memory::Space, pages, task};

unsafe extern "C" {
    fn oslab_judge_input_uart(bytes: *const u8, length: u64);
}

pub(crate) fn arguments(space: &Space, name: u64, length: u64, descriptors: u64, count: u64) -> Result<Vec<Vec<u8>>, i32>{
    if count == 0 {return Err(-22);}
    if count > 32 {return Err(-7);}
    if count == 1 && descriptors != 0 || descriptors % 8 != 0 {return Err(-22);}
    let (name, length) = crate::minifs::user_name(space, name, length)?;
    let mut args = vec![name[..length].to_vec()];  // 实验10，程序名本身是 argv 的第一项，后面才是附加参数
    let mut total = length + 1;
    let mut records = vec![0u8; (count as usize - 1) * 16];  // 每个额外参数用16字节描述地址和长度等信息
    unsafe { space.copy(records.as_mut_ptr(), descriptors, records.len() as u64, false)? };
    for record in records.chunks_exact(16) {
        let address = u64::from_le_bytes(record[..8].try_into().unwrap());
        let length = u32::from_le_bytes(record[8..12].try_into().unwrap()) as usize;
        if u32::from_le_bytes(record[12..].try_into().unwrap()) != 0 {return Err(-22);}
        if length > 255 {return Err(-36);}
        total += length + 1;  // 计算总长度要把每个字符串末尾的零也算进去
        if total > 4096 {return Err(-7);}
        let mut bytes = vec![0u8; length];
        unsafe { space.copy(bytes.as_mut_ptr(), address, length as u64, false)? };  // 把参数复制到内核，再放入子任务的栈，父任务无需一直保留原缓冲
        if bytes.contains(&0) || core::str::from_utf8(&bytes).is_err() {return Err(-22);}  // 拒绝内嵌零和无效的 UTF-8，防止读到半截参数
        args.push(bytes);
    }
    if (total + (args.len() + 3) * 8 + 15) & !15 > 8192 {return Err(-7);}
    Ok(args)
}

pub fn run(){
    let free = pages::free_count();
    unsafe { crate::lab_api::oslab_judge_lab_10_testcase() };
    assert_eq!(pages::free_count(), free);
    assert!(crate::mq::clean());
    let _ = console::write_line(format_args!("[LAB10 spawn] completed free={}", free));
}

pub fn shell(){
    let free = pages::free_count();
    let interactive = matches!(option_env!("OSLAB_INTERACTIVE_SHELL"), Some("1"));  // 编译时决定由人输入命令还是使用下面的测试脚本
    let input = b"\nca notes\ncat notes\nrm notes\ncat notes\nexit\n";  // 故意先输错命令，再读文件、删除并重读，检查 shell 出错后还能继续
    shell_session((!interactive).then_some(input.as_slice()), "LAB10");
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB10 shell] PASS scripted={} status=0 free={}", !interactive, free));
}

pub(crate) fn shell_session(input: Option<&[u8]>, label: &str){
    crate::minifs::course_mount();  // 串口和图形演示共用这个入口，先挂载应用所在的内存镜像
    unsafe { crate::teaching::run("files").expect("prepare shell notes") };
    let mut file = ptr::null();
    let mut length = 0;
    assert_eq!(unsafe { crate::minifs::oslab_minifs_lookup(b"shell".as_ptr(), 5, &mut file, &mut length) }, 0);  // 从目录里找真实的 shell 程序，后面的命令由它解释
    let arg = crate::lab_api::OslabArgument { bytes: b"shell".as_ptr(), length: 5 };
    let mut id = 0;
    assert_eq!(unsafe { task::oslab_task_create_args(file, length, 1, &arg, &mut id) }, 0);
    assert_eq!(task::oslab_task_set_stdin_owner(id), 0);  // 把标准输入交给 shell，这时它才能读到终端命令
    if let Some(input) = input {  // 自动测试才注入脚本，交互模式由后面运行的 shell 等待输入
        unsafe { oslab_judge_input_uart(input.as_ptr(), input.len() as u64) };
    }
    let _ = console::write_line(format_args!("[{} shell] begin", label));
    console::flush();
    assert_eq!(task::oslab_task_run(), 0);
    let (mut status, mut reason) = (99, 99);
    assert_eq!(unsafe { task::oslab_task_join(id, &mut status, &mut reason) }, 0);  // shell 退出后收取状态并释放自己的地址空间
    assert_eq!((status, reason), (0, 1));
    let _ = console::write_line(format_args!("[{} shell] end", label));
    assert_eq!(crate::minifs::oslab_minifs_unmount(), 0);
    assert_eq!(task::stdin_owner(), 0);  // 所有前台任务结束后，标准输入不应还指向旧任务
    assert!(crate::mq::clean());
}

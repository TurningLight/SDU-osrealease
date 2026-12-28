use crate::{console, mq, pages, task};

pub fn run(){
    let free = pages::free_count();  // 实验11，记录进组前的空闲页数，每一组结束后分别比较
    unsafe {
        crate::lab_api::oslab_judge_lab_11_group_concurrency_testcase();  // 先让多个任务同时参与，检查调度和任务间通信能否配合
        crate::lab_api::oslab_judge_lab_11_group_lifecycle_testcase();
    }
    assert_eq!(task::stdin_owner(), 0);  // 生命周期测试结束后，退出的任务不能继续占着标准输入
    assert!(mq::clean());
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB11 lifecycle] completed free={}", free));
    unsafe {
        crate::lab_api::oslab_judge_lab_11_group_shell_file_testcase();  // 把 shell、编辑器和文件接口放在一起验证，检查修改能否读回
        crate::lab_api::oslab_judge_lab_11_group_shell_recovery_testcase();  // 故意触发命令错误，再检查 shell 能否继续接收下一条命令
    }
    assert_eq!(task::stdin_owner(), 0);
    assert!(mq::clean());
    assert_eq!(pages::free_count(), free);
    let _ = console::write_line(format_args!("[LAB11 applications] completed free={}", free));
    unsafe { crate::lab_api::oslab_judge_lab_11_group_soak_testcase() };  // 两种语言各跑4轮，每轮256个子任务，日志里共2048条 SOAK_ID
    assert_eq!(task::stdin_owner(), 0);
    assert!(mq::clean());
    assert_eq!(pages::free_count(), free);  // 长时间反复启动后再对照最初页数，检查资源有没有越用越少
    let _ = console::write_line(format_args!("[LAB11 soak] completed free={}", free));
}

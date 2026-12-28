.section .text.user_run,"ax"
.option push
.option norelax
.balign 4
.global user_run
.type user_run,@function
user_run:
    .irp n,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    sd x\n, (\n * 8)(a4)  # 先保存内核寄存器，用户程序结束或让出时还要回到这里的调用者
    .endr
    csrrci t0, sstatus, 2
    sd t0, 256(a4)
    csrr t0, satp
    sd t0, 264(a4)
    beq t0, a0, .Lroot_ready  # 根页表没变就省去切换，仍要走下面的取指同步
    csrw satp, a0
    sfence.vma zero, zero  # 刷掉上一张页表留下的地址翻译
.Lroot_ready:
    fence.i  # 实验5，同一物理页可能刚从程序 A 换成 B，取指时要看到新代码
    csrw sscratch, a3  # 用户态发生陷阱时，从这里取专用内核栈顶
    bnez a6, .Lresume_user  # 有暂停现场就恢复，没有才从 ELF 入口第一次启动
    csrw sepc, a1
    li t0, 0x40100
    csrc sstatus, t0
    li t0, 0x20
    csrs sstatus, t0
    mv sp, a2
    .irp n,1,3,4,5,6,7,8,9,12,13,14,16,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    mv x\n, zero
    .endr
    mv a1, a5  # a1 指向用户栈上的参数指针表
    mv a0, a7  # a0 传入参数个数，用户程序据此读取 argv
    mv a5, zero
    mv a7, zero
    sret
.Lresume_user:
    mv t6, a6
    ld t0, 256(t6)
    csrw sstatus, t0
    ld t0, 264(t6)
    csrw sepc, t0  # 让出后从保存的位置继续，避免重新执行程序入口
    .irp n,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30
    ld x\n, (\n * 8)(t6)
    .endr
    ld t6, 248(t6)  # t6 一直用来定位现场，其他寄存器取完才能恢复它自己
    sret
.global user_resume
user_resume:
    ret
.size user_run, .-user_run
.option pop

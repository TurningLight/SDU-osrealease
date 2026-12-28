.section .text.trap,"ax"
.balign 4
.global trap_entry
.type trap_entry,@function
trap_entry:
    csrrw sp, sscratch, sp  # 实验3，用 sscratch 取出内核栈顶，同时保留被打断时的 sp
    beqz sp, .Lsupervisor  # 内核运行时 sscratch 为0，走下面的分支换回原栈
    addi sp, sp, -304  # 在内核栈上给 trap.rs 的 Frame 留出304字节
    sd t0, 40(sp)
    csrr t0, sscratch
    sd t0, 16(sp)  # 用户的 sp 是 x2，放在第2号寄存器对应的位置
    csrw sscratch, zero  # 处理期间再次陷入时就能认出来源是内核
    addi t0, sp, 304
    sd t0, 288(sp)
    j .Lcommon
.Lsupervisor:
    csrrw sp, sscratch, sp
    addi sp, sp, -304
    sd t0, 40(sp)
    addi t0, sp, 304
    sd t0, 16(sp)
    sd zero, 288(sp)
.Lcommon:
    sd zero, 0(sp)
    .irp n,1,3,4,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    sd x\n, (\n * 8)(sp)
    .endr
    csrr t0, sstatus
    sd t0, 256(sp)
    csrr t0, sepc
    sd t0, 264(sp)  # 记录被打断的位置，返回前允许 Rust 修改这个地址
    csrr t0, scause
    sd t0, 272(sp)
    csrr t0, stval
    sd t0, 280(sp)
    sd zero, 296(sp)
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop
    mv tp, zero
    mv a0, sp  # 把整份现场的起始地址作为第一个参数传给 Rust
    call trap_dispatch
    ld t0, 256(sp)
    csrw sstatus, t0
    ld t0, 264(sp)
    csrw sepc, t0  # 这里写回的是处理后的返回地址
    ld t0, 288(sp)
    csrw sscratch, t0
    .irp n,1,3,4,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    ld x\n, (\n * 8)(sp)
    .endr
    ld t0, 40(sp)
    ld sp, 16(sp)
    sret  # 按恢复后的状态和 sepc 回到原程序或内核
.size trap_entry, .-trap_entry

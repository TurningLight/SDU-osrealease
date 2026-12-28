.section .text.trap_probe,"ax"
.balign 4
.global trap_probe
.type trap_probe,@function
trap_probe:
    addi sp, sp, -128
    sd ra, 0(sp)
    sd s0, 8(sp)
    sd s1, 16(sp)
    sd s2, 24(sp)
    sd s3, 32(sp)
    sd s4, 40(sp)
    sd s5, 48(sp)
    sd s6, 56(sp)
    sd s7, 64(sp)
    sd s8, 72(sp)
    sd s9, 80(sp)
    sd s10, 88(sp)
    sd s11, 96(sp)
    sd a0, 104(sp)
    li t0, 0x12345678  # 在栈上放两个已知数，中断回来后检查有没有被踩坏
    sd t0, 112(sp)
    li t0, 0x23456789
    sd t0, 120(sp)
    sd sp, 256(a0)
    sd gp, 264(a0)
    sd tp, 272(a0)
    .irp n,1,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    li x\n, (4096 + \n)  # 每个被测寄存器写不同的值，恢复时串了位置也能查出来
    .endr
    li t0, 5000000
.global trap_probe_begin
trap_probe_begin:
    addi t0, t0, -1  # 给时钟中断留出时间，再用保存的 pc 判断它是否落在这段循环内
    bnez t0, trap_probe_begin
.global trap_probe_end
trap_probe_end:
    ld t0, 104(sp)
    sd zero, 0(t0)
    sd zero, 40(t0)
    .irp n,1,2,3,4,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    sd x\n, (\n * 8)(t0)
    .endr
    ld t1, 112(sp)  # 连同寄存器一起带回第一个栈标记，交给 Rust 核对
    sd t1, 280(t0)
    ld t1, 120(sp)
    sd t1, 288(t0)
    ld ra, 0(sp)
    ld s0, 8(sp)
    ld s1, 16(sp)
    ld s2, 24(sp)
    ld s3, 32(sp)
    ld s4, 40(sp)
    ld s5, 48(sp)
    ld s6, 56(sp)
    ld s7, 64(sp)
    ld s8, 72(sp)
    ld s9, 80(sp)
    ld s10, 88(sp)
    ld s11, 96(sp)
    addi sp, sp, 128
    ret
.size trap_probe, .-trap_probe

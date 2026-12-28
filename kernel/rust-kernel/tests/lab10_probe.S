.section .text.lab10_probe,"ax"
.option push
.option norvc
.balign 4
.global lab10_owner_start
.global lab10_owner_end
lab10_owner_start:
    li s0, 0x20000
    addi a0, s0, 64
    ld a1, 32(s0)
    li a2, 0
    li a3, 1
    ld a4, 0(s0)
    li a7, 1032  # 1032 请求按名字启动子程序，结果是任务号或负的错误码
    ecall
    sd a0, 8(s0)
    li a7, 124
    ecall
    ld t0, 24(s0)
    bnez t0, 1f
    ld a0, 0(s0)
    addi a1, s0, 256
    li a7, 1026  # 通过实验8的接收接口等待子任务的完成通知
    ecall
    sd a0, 16(s0)
    li a7, 124
    ecall
1:
    li a0, 0
    li a7, 93
    ecall
lab10_owner_end:
.global lab10_exit_start
.global lab10_exit_end
lab10_exit_start:
    li a0, 263
    li a7, 93
    ecall
lab10_exit_end:
.global lab10_fault_start
.global lab10_fault_end
lab10_fault_start:
    ld t0, 0(zero)
lab10_fault_end:
.global lab10_read_start
.global lab10_read_end
lab10_read_start:
    li s0, 0x20000
    li a0, 0
    mv a1, s0
    li a2, 1
    li a7, 63  # 第一次读可能因前台交接被取消，结果保存后交回 CPU
    ecall
    sd a0, 8(s0)
    li a7, 124
    ecall
    ld t0, 24(s0)
    bnez t0, 2f
    li a0, 0
    mv a1, s0
    li a2, 1
    li a7, 63  # 再次发起读请求，检查重新获得前台后能否正常取字节
    ecall
    sd a0, 16(s0)
    li a7, 124
    ecall
2:
    li a0, 0
    li a7, 93
    ecall
lab10_read_end:
.option pop

.section .text.lab6_yield,"ax"
.option push
.option norvc
.balign 4
.global lab6_yield_start
.global lab6_yield_end
lab6_yield_start:
    .irp n,1,3,4,5,6,7,8,9,10,11,12,13,14,15,16,18,19,20,21,22,23,24,25,26,27,28,29,30
    li x\n, (24576 + \n)  # 各寄存器填不同的数，恢复后可逐项核对
    .endr
    li sp, 0x21000  # 故意让用户栈指向未映射页，内核处理陷阱必须用自己的栈
    li t6, 0x20000
    li t0, 1
    sd t0, 512(t6)
    li t0, 24581
    li a7, 124
    ecall  # 第一次交回 CPU，回来后立即记录各寄存器
    .irp n,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    sd x\n, (\n * 8)(t6)
    .endr
    li t0, 2
    sd t0, 512(t6)
    li a7, 124
    ecall  # 第二次让出，恢复时应继续执行下面的阶段3
    li t0, 3
    sd t0, 512(t6)
    li a0, 7  # 只有两次恢复都完成后才会带着7退出
    li a7, 93
    ecall
lab6_yield_end:
.option pop

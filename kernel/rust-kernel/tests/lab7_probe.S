.section .text.lab7_probe,"ax"
.option push
.option norvc
.balign 4
.global lab7_exit_start
.global lab7_exit_end
lab7_exit_start:
    li t0, 0x20000
    sd a0, 0(t0)  # 从这里依次记录 argc、argv 和栈顶，让内核核对启动参数
    sd a1, 8(t0)
    sd sp, 16(t0)
    li a0, 0
    li a7, 93
    ecall
lab7_exit_end:
.global lab7_read_start
.global lab7_read_end
lab7_read_start:
    li s0, 0x20000
    li a0, 0
    li a1, 0x30000
    li a2, 4
    li a7, 63
    ecall  # 从标准输入请求四字节，可能先挂起，稍后从下一行继续
    sd a0, 0(s0)
    li t0, 0x30000
    lwu t1, 0(t0)  # 读回四字节缓冲区，检查收到一字节时其余三字节有没有被改动
    sd t1, 8(s0)
    li a0, 0
    li a7, 93
    ecall
lab7_read_end:
.option pop

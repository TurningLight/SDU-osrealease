.section .text.lab8_probe,"ax"
.option push
.option norvc
.balign 4
.global lab8_recv_start
.global lab8_recv_end
lab8_recv_start:
    li s0, 0x20000
    ld a0, 0(s0)
    li a1, 0x30000
    li a7, 1026  # 1026 请求接收消息，a0 为队列号，a1 为接收地址
    ecall
    sd a0, 8(s0)  # 保存恢复后的返回值，供内核区分成功、地址错误和队列失效
    li a0, 0
    li a7, 93
    ecall
lab8_recv_end:
.option pop

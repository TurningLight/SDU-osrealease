.section .text.lab5_probe,"ax"
.option push
.option norvc
.balign 4
.global lab5_probe_start
.global lab5_probe_end
lab5_probe_start:
    li s0, 0x20000
    li a0, 3  # 故意传不支持的描述符3，检查 write 是否返回 -9
    li a1, 0
    li a2, 0
    li a7, 64
    ecall
    sd a0, 0(s0)
    li a0, 1
    li a1, -2
    li a2, 4
    ecall
    sd a0, 8(s0)
    li a0, 2
    li a1, 0x20ffe  # 从页尾前两个字节开始写四字节，下一页缺失时连开头的 XY 也不能输出
    li a2, 4
    ecall
    sd a0, 16(s0)
    li a0, 1
    li a1, -1
    li a2, 0
    ecall
    sd a0, 24(s0)
    li a0, 2
    addi a1, s0, 64
    li a2, 6  # 合法写入包含换行的六字节，终端能看到一行 [IO5]
    ecall
    sd a0, 32(s0)
    li a0, 0x123  # 退出时传291，内核只收低8位的35
    li a7, 93
    ecall
    sd zero, 40(s0)  # 如果 exit 错误地返回，这条指令就会改坏原来的标记
lab5_probe_end:
.option pop

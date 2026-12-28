.section .text.lab12_probe,"ax"
.option push
.option norvc
.balign 4
.global lab12_probe_start
.global lab12_probe_end
lab12_probe_start:
    li t0, 0xffffffd000000000
    ld t1, 0(t0)  # 故意从用户态读内核的设备窗口，预期此处触发访问异常
    li a0, 3
    li a7, 93
    ecall
lab12_probe_end:
.option pop

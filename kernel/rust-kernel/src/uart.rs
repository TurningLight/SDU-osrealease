use core::ptr::{read_volatile, write_volatile};

/*
从串口基址偏移5个单位读取状态：
THRE 表示可以写下一个字节
*/
const UART: usize = crate::platform::UART0_BASE as usize;
const LSR: usize = 5;
const DR: u8 = 0x01;  // 接收缓冲里有字节时这一位为1
const THRE: u8 = 0x20;
const TEMT: u8 = 0x40;  // 发送缓冲和移位寄存器都空，最后一位也已发出

fn uart_status() -> u8{ unsafe { read_volatile((UART + LSR) as *const u8) }}  
//用易失读写访问设备，保证循环每次真的去读寄存器

#[unsafe(no_mangle)]
pub extern "C" fn oslab_uart_put(byte: u8){
    while uart_status() & THRE == 0 {core::hint::spin_loop();}  // 等发送缓冲空出位置，再向数据寄存器写一个字节
    unsafe { write_volatile(UART as *mut u8, byte) };
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_uart_try_get() -> i32  {
    if uart_status() & DR == 0 {return -1;}  // 用负数表示暂时没收到，实际数据可以是0到255
    unsafe { i32::from(read_volatile(UART as *const u8)) }
}

#[unsafe(no_mangle)]
pub extern "C" fn oslab_uart_flush(){
    while uart_status() & TEMT == 0 {core::hint::spin_loop();}
}
// DR表示有数据。无数据返回-1，避免把有效字节0当成空
// flush等TEMT，连正在发送的最后一字节也要送完。
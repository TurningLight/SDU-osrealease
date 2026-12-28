use core::ptr::NonNull;
use oslab_virtio_input::{EventRecord, InputAdapter, KEYBOARD_SOURCE};
use virtio_drivers::{device::input::VirtIOInput, transport::mmio::{MmioTransport, VirtIOHeader}};
use crate::{devices, graphics_hal::KernelHal, memory::Space, pages, runtime};

struct Keyboard {
    device: InputAdapter<KernelHal, MmioTransport<'static>>,
    index: usize,
}

static KEYBOARD: runtime::KernelCell<Option<Keyboard>> = runtime::KernelCell::new(None);

fn reset(index: usize) -> bool{
    unsafe { devices::window(index).add(0x70 / 4).write_volatile(0) };  // 向设备状态寄存器写0请求复位，等两个队列都停用才算完成
    for _ in 0..1000000 {
        if devices::read(index, 0x70) == 0 {
            for queue in 0..2 {
                unsafe { devices::window(index).add(0x30 / 4).write_volatile(queue) };
                if devices::read(index, 0x44) != 0 {return false;}
            }
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

pub fn start() -> Result<(), i32>{
    let _irq = pages::Irq::off();
    KEYBOARD.with(|state| {
        if state.is_some() {return Err(-16);}
        for index in 0..8 {
            if devices::read(index, 0) != 0x74726976 || devices::read(index, 4) != 2 || devices::read(index, 8) != 18 {continue;}  // 类型18表示输入设备，键盘和平板还需要按能力区分
            if !reset(index) {return Err(-5);}
            let header = NonNull::new(devices::window(index).cast::<VirtIOHeader>()).ok_or(-19)?;
            let transport = unsafe { MmioTransport::new(header, 4096) }.map_err(|_| -5)?;
            let mut device = VirtIOInput::<KernelHal, _>::new(transport).map_err(|_| -12)?;
            let supported = device.ev_bits(1).map_err(|_| -5)?.get(3).is_some_and(|bits| bits & 64 != 0);  // 检查是否支持 A 键，用它区分键盘和只报告坐标的平板
            if !supported {
                if !reset(index) {core::mem::forget(device); return Err(-5);}
                drop(device);
                continue;
            }
            let device = InputAdapter::attach(device, KEYBOARD_SOURCE).map_err(|_| -5)?;
            *state = Some(Keyboard { device, index });
            return Ok(());
        }
        Err(-19)
    })
}

pub fn stop() -> Result<(), i32>{
    let _irq = pages::Irq::off();
    KEYBOARD.with(|state| {
        let Some(keyboard) = state.as_ref() else {return Ok(());};
        if !reset(keyboard.index) {return Err(-5);}  // 先复位再释放缓冲区，避免设备继续写入已经归还的页
        *state = None;
        Ok(())
    })
}

pub fn read(space: &Space, address: u64, capacity: u64, flags: u64) -> Result<u64, i32>{
    let bytes = capacity.checked_mul(16).ok_or(-75)?;  // 系统调用1034按事件条数传容量，每条编码后占16字节
    if !(1..=16).contains(&capacity) || flags != 0 {return Err(-22);}
    let _irq = pages::Irq::off();
    KEYBOARD.with(|state| {
        let keyboard = state.as_mut().ok_or(-19)?;
        keyboard.device.ack_interrupt();
        keyboard.device.poll();
        let mut events = [EventRecord::default(); 16];
        let count = keyboard.device.peek(&mut events[..capacity as usize]).map_err(|_| -22)?;  // 先查看能装下的完整事件组，此时还没有从队列删除
        if count == 0 {return Ok(0);}
        space.validate(address, bytes, true)?;  // 检查用户声明的整个接收区，写不进去时保留事件
        let mut encoded = [0u8; 256];
        for (event, record) in events[..count].iter().zip(encoded.chunks_exact_mut(16)) {
            event.encode_le(record.try_into().unwrap());  // 按小端序编码事件，包含按键码、按下或松开状态等信息
        }
        unsafe { space.copy(encoded.as_mut_ptr(), address, count as u64 * 16, true)? };
        keyboard.device.commit(count).map_err(|_| -5)?;  // 等用户空间复制成功才确认消费，失败后可以再读
        Ok(count as u64)
    })
}

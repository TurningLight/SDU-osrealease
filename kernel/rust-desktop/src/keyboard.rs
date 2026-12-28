include!("../../rust-kernel/src/keyboard.rs");

pub fn keys(out: &mut [EventRecord]) -> usize{
    KEYBOARD.with(|k| {
        let d = &mut k.as_mut().unwrap().device;
        d.ack_interrupt();
        d.poll();
        d.read(out).unwrap()
    })
}

pub struct Mouse {
    dev: VirtIOInput<KernelHal, MmioTransport<'static>>,
    slot: usize,
    span: [u32; 2],
    pub xy: [i32; 2],
    down: bool,
}

impl Mouse {
    pub fn start() -> Self{
        let kb = KEYBOARD.with(|k| k.as_ref().unwrap().index);
        let slot = (0..8).find(|&i| i != kb && devices::read(i,8) == 18).unwrap();  // 另找一个 VirtIO 输入源，避免重复使用键盘
        assert!(reset(slot));
        let header = NonNull::new(devices::window(slot).cast::<VirtIOHeader>()).unwrap();
        let transport = unsafe { MmioTransport::new(header,4096) }.unwrap();
        let mut dev = VirtIOInput::<KernelHal,_>::new(transport).unwrap();
        let span = [0,1].map(|a| dev.abs_info(a).unwrap().max);  // 记录 X、Y 方向的上限，给后面的像素映射使用
        let _ = crate::console::write_line(format_args!("[Luma] tablet={} axes={:?} keyboard={}",slot,span,kb));
        Self {dev,slot,span,xy:[510,460],down:false}
    }
    pub fn poll(&mut self, mut send: impl FnMut(i32,i32,bool,i32)){
        self.dev.ack_interrupt();
        for _ in 0..32 {
            let Some(e) = self.dev.pop_pending_event() else {break;};
            match (e.event_type,e.code) {
                (3,c @ 0..=1) => {
                    let i = c as usize;
                    let end = [crate::screen::W-1,crate::screen::H-1][i];
                    self.xy[i] = ((e.value.min(self.span[i]) as u64 * end as u64) / self.span[i].max(1) as u64) as i32;  // 把 X 和 Y 按原来的上限映射到画面内
                }
                (1,272) => self.down = e.value != 0,
                (2,8) => send(self.xy[0],self.xy[1],self.down,e.value as i32),  // wheel 从这里上报，不改变当前的按键状态
                (0,0) => send(self.xy[0],self.xy[1],self.down,0),  // 同步标记到达后把 X、Y 和按键状态一起交给桌面
                _ => {}
            }
        }
    }
}
impl Drop for Mouse {
    fn drop(&mut self){ assert!(reset(self.slot)); }  // 先 reset 再放开内存，避免继续写入
}

use crate::{console,devices,graphics_hal::KernelHal,minifs};
use core::ptr::NonNull;
use virtio_drivers::{device::blk::VirtIOBlk,transport::mmio::{MmioTransport,VirtIOHeader},Error,Result};

const BANK:usize=4096;  // 一个区有4096个512字节的块，一个盘有2个区
const MAGIC:&[u8;8]=b"LUMAFS01";
fn crc(data:&[u8])->u32{
    let mut sum=!0u32;
    for &b in data {
        sum^=b as u32;
        for _ in 0..8 {sum=(sum>>1)^((sum&1).wrapping_neg()&0xedb88320);}
    }
    !sum
}
fn word(buf:&[u8])->u32{ u32::from_le_bytes(buf[..4].try_into().unwrap()) }

pub struct Disk {
    dev:VirtIOBlk<KernelHal,MmioTransport<'static>>,
    generation:u64,  // 记录保存次数，用来找出较新的版本
    bank:usize,
    pub recovered:bool,
}
impl Disk {
    pub fn open()->Result<Self>{
        let i=(0..8).find(|&i|devices::read(i,8)==2).ok_or(Error::IoError)?;
        let header=NonNull::new(devices::window(i).cast::<VirtIOHeader>()).unwrap();
        let transport=unsafe {MmioTransport::new(header,4096)}.map_err(|_|Error::IoError)?;
        let dev=VirtIOBlk::new(transport)?;
        if dev.readonly() || dev.capacity()!=2*BANK as u64 {return Err(Error::IoError);}  // 只使用可写的4 MiB盘
        minifs::prepare();
        let mut disk=Self {dev,generation:0,bank:1,recovered:false};
        let mut headers=[[0;512];2];
        let mut choices=alloc::vec::Vec::new();
        for (bank,h) in headers.iter_mut().enumerate(){
            disk.dev.read_blocks(bank*BANK,h)?;  // 先读一个区的头，检查版本、长度和 CRC32
            if bank==0 && &h[..8]==b"LUMANEW1" && h[8..].iter().all(|&b|b==0){continue;}
            if h.iter().all(|&b|b==0){continue;}
            let generation=u64::from_le_bytes(h[8..16].try_into().unwrap());
            let n=word(&h[16..]) as usize;
            if &h[..8]!=MAGIC || crc(&h[..24])!=word(&h[24..]) || generation==0 || !(4..=(BANK-1)*512).contains(&n){
                disk.recovered=true;
                continue;
            }
            choices.push((generation,bank,n,word(&h[20..])));
        }
        choices.sort_unstable();
        while let Some((generation,bank,n,sum))=choices.pop(){  // 先试较新的一份，内容有错再试上一份
            let mut data=alloc::vec![0;n.next_multiple_of(512)];
            for (j,block) in data.chunks_exact_mut(512).enumerate(){disk.dev.read_blocks(bank*BANK+j+1,block)?;}
            data.truncate(n);
            if crc(&data)==sum && minifs::restore(&data).is_some(){  // 先验 CRC32，再检查目录，成功后恢复这一份
                disk.generation=generation;
                disk.bank=bank;
                let _=console::write_line(format_args!("[Luma] restored generation={} fallback={}",generation,disk.recovered));
                return Ok(disk);
            }
            disk.recovered=true;
        }
        if disk.recovered || &headers[0][..8]!=b"LUMANEW1" {return Err(Error::IoError);}  // 旧盘无法恢复时退出，不能当作新盘重新写入
        minifs::changed();
        disk.sync()?;
        Ok(disk)
    }
    pub fn sync(&mut self)->Result<()>{
        if !minifs::pending(){return Ok(());}
        let mut data=minifs::pack();
        let n=data.len();
        if n>(BANK-1)*512 {return Err(Error::IoError);}
        let generation=self.generation.checked_add(1).ok_or(Error::IoError)?;
        let bank=1-self.bank;  // 写另一区，保留上次已经成功写入的文件
        let mut h=[0u8;512];
        h[..8].copy_from_slice(MAGIC);
        h[8..16].copy_from_slice(&generation.to_le_bytes());
        h[16..20].copy_from_slice(&(n as u32).to_le_bytes());
        h[20..24].copy_from_slice(&crc(&data).to_le_bytes());  // 正文用另一个 CRC32，读入时先验头再验正文
        let sum=crc(&h[..24]);
        h[24..28].copy_from_slice(&sum.to_le_bytes());
        data.resize(n.next_multiple_of(512),0);
        for (j,block) in data.chunks_exact(512).enumerate(){self.dev.write_blocks(bank*BANK+j+1,block)?;}
        self.dev.flush()?;  // 先确认文件内容已写入磁盘
        self.dev.write_blocks(bank*BANK,&h)?;  // 再写带有新版本的头，作为这次保存的标记
        self.dev.flush()?;
        self.bank=bank;  // 正文和头刷新成功后把这个区作为当前版本
        self.generation=generation;
        minifs::synced();  // 写入成功，移除待写盘标记
        let _=console::write_line(format_args!("[Luma] synced generation={} bytes={}",generation,n));
        Ok(())
    }
}

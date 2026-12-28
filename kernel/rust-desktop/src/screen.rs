use alloc::{collections::BTreeMap,vec,vec::Vec};
pub const W:i32=1152;
pub const H:i32=720;
pub const WHITE:u32=0xffffff;
pub const INK:u32=0x17253f;
pub const MUTED:u32=0x536583;
pub const BLUE:u32=0x245ee0;
pub const BG:u32=0xf7f9ff;
const N:usize=(W*H) as usize;  // 一帧有1152×720个像素，一个像素用4字节
const WALL:&[u8]=include_bytes!("../build/backdrop.bin");
const ICONS:&[u8]=include_bytes!("../build/icons.bin");
const FONTS:&[u8]=include_bytes!("../build/fonts.bin");
const THUMBS:&[u8]=include_bytes!("../build/thumbs.bin");

pub struct Canvas {
    px:Vec<u32>,  // 当前帧的像素，窗口和图标画在这里
    back:Vec<u32>,  // 保留一份背景，移动窗口时可以恢复原来的画面
    theme:usize,
    fonts:BTreeMap<(u8,char),&'static [u8]>,
}

fn blend(dst:u32,src:u32,a:u32)->u32{
    let inv=256-a;
    let rb=((dst&0xff00ff)*inv+(src&0xff00ff)*a)>>8;
    let g=((dst&0xff00)*inv+(src&0xff00)*a)>>8;
    0xff000000 | rb&0xff00ff | g&0xff00
}

impl Canvas {
    pub fn new()->Self{
        let mut fonts=BTreeMap::new();
        let mut f=FONTS;
        while f.len()>=10 {
            let c=char::from_u32(u32::from_le_bytes(f[..4].try_into().unwrap())).unwrap();
            let end=10+f[7] as usize*f[8] as usize;
            fonts.insert((f[4],c),&f[..end]);  // 按字库 ID 和文字查找字形，不必重复读整个字库
            f=&f[end..];
        }
        Self {px:vec![0;N],back:vec![0;N],theme:usize::MAX,fonts}
    }
    pub fn present(&self){
        crate::gpu_session::with_display(|gpu| {
            let data=gpu.prepare_frame(W as u32,H as u32).map_err(|_|5i64)?;
            unsafe {core::ptr::copy_nonoverlapping(self.px.as_ptr().cast::<u8>(),data.as_mut_ptr(),N*4);}  // 画完一整帧后再把像素复制给 GPU
            gpu.present_frame().map_err(|_|5i64)?;
            Ok(())
        }).unwrap();
    }
    pub fn wallpaper(&mut self,id:usize){
        if self.theme!=id {  // 只在背景改变时重新读入像素
            let mut pos=0;
            for run in WALL.chunks_exact(8){
                let len=u32::from_le_bytes(run[..4].try_into().unwrap()) as usize;  // 一组8字节，前4字节是重复次数，后4字节是 BGRA
                if pos>=id*N {
                    let a=pos-id*N;
                    self.back[a..a+len].fill(u32::from_le_bytes(run[4..].try_into().unwrap()));
                }
                pos+=len;
                if pos==(id+1)*N {break;}
            }
            self.theme=id;
        }
        self.px.copy_from_slice(&self.back);  // 先把背景放回当前帧，再从后向前画窗口
    }
    pub fn rect(&mut self,x:i32,y:i32,w:i32,h:i32,c:u32){
        let (x1,x2)=(x.max(0) as usize,(x+w).min(W).max(0) as usize);
        if x1>=x2{return;}
        for j in y.max(0)..(y+h).min(H) {
            let start=(j*W) as usize;
            self.px[start+x1..start+x2].fill(c|0xff000000);
        }
    }
    pub fn panel(&mut self,x:i32,y:i32,w:i32,h:i32,r:i32,c:u32,a:u32){
        let r=r.min(h/2).min(w/2);
        for j in y.max(0)..(y+h).min(H){
            let d=(r-1-(j-y).min(y+h-j-1)).max(0);
            let mut edge=0;
            while (r-edge)*(r-edge)+d*d>r*r {edge+=1;}
            let l=(x+edge).max(0);
            let u=(x+w-edge).min(W);
            if l>=u {continue;}
            let row=&mut self.px[(j*W+l) as usize..(j*W+u) as usize];
            if a>=255 {row.fill(c|0xff000000);} else {for v in row {*v=blend(*v,c,a);}}
        }
    }
    pub fn round(&mut self,x:i32,y:i32,w:i32,h:i32,r:i32,c:u32){ self.panel(x,y,w,h,r,c,256); }
    pub fn dot(&mut self,x:i32,y:i32,r:i32,c:u32){ self.round(x-r,y-r,r*2+1,r*2+1,r,c); }
    pub fn line(&mut self,x:i32,y:i32,u:i32,v:i32,n:i32,c:u32){
        let steps=(u-x).abs().max((v-y).abs()).max(1);
        for j in 0..=steps {self.rect(x+(u-x)*j/steps,y+(v-y)*j/steps,n,n,c);}
    }
    pub fn text(&mut self,x:i32,y:i32,f:u8,c:u32,t:&str,max:i32)->i32{
        let mut at=x;
        for ch in t.chars() {
            let g=self.fonts.get(&(f,ch)).or_else(||self.fonts.get(&(f,'?'))).copied().unwrap();
            if at+g[9] as i32>x+max {break;}
            let left=at+g[5] as i8 as i32;
            let top=y+g[6] as i8 as i32;
            for (j,row) in g[10..].chunks_exact(g[7] as usize).enumerate() {
                let py=top+j as i32;
                if !(0..H).contains(&py){continue;}
                for (i,&a) in row.iter().enumerate(){
                    let px=left+i as i32;
                    if a>0 && (0..W).contains(&px) {
                        let p=&mut self.px[(py*W+px) as usize];
                        *p=blend(*p,c,a as u32);  // 按字形的 alpha 调整文字色和背景色
                    }
                }
            }
            at+=g[9] as i32;
        }
        at
    }
    pub fn label(&mut self,x:i32,y:i32,c:u32,t:&str){ self.text(x,y,0,c,t,W); }
    fn image(&mut self,x:i32,y:i32,w:i32,h:i32,data:&[u8],id:usize){
        let n=(w*h*4) as usize;
        for (i,b) in data[id*n..(id+1)*n].chunks_exact(4).enumerate(){
            let u=x+i as i32%w;
            let v=y+i as i32/w;
            if (0..W).contains(&u) && (0..H).contains(&v) {
                let p=&mut self.px[(v*W+u) as usize];
                *p=blend(*p,u32::from_le_bytes(b.try_into().unwrap()),b[3] as u32);  // 图标的 alpha 为0时保留原来的背景
            }
        }
    }
    pub fn icon(&mut self,x:i32,y:i32,id:usize){ self.image(x,y,52,52,ICONS,id); }
    pub fn thumb(&mut self,x:i32,y:i32,id:usize){ self.image(x,y,132,84,THUMBS,id); }
    pub fn logo(&mut self,x:i32,y:i32,s:i32){
        for j in 0..3 {
            let a=x+(j*5)*s;
            let b=y+(j-1)*(j-1)*s*4;
            self.line(a,b+10*s,a+5*s,b,3*s,[0x8ce7ff,WHITE,0xffcd96][j as usize]);
        }
    }
    pub fn boot(&mut self){
        for i in 0..=18 {  // 开机动画有19帧，图标上移的同时进度从0走到100%
            let start=crate::trap::time();
            self.rect(0,0,W,H,0x0c162f);
            let y=263+(18-i)*(18-i)/12;
            self.logo(540,y,4);
            self.text(524,y+126,4,WHITE,"Luma",140);
            self.round(470,447,212,5,2,0x293651);
            self.round(470,447,4+i*208/18,5,2,0x96deff);
            self.present();  // 画完一步提交一帧，显示启动过程
            if i==0 || i==18 {let _=crate::console::write_line(format_args!("[Luma] boot {}",i));}
            while crate::trap::time()-start<550000 {core::hint::spin_loop();}
        }
    }
    pub fn cursor(&mut self,x:i32,y:i32){
        for (dx,dy,c) in [(1,2,0x1b2540),(0,0,WHITE)] {
            for j in 0..18 {self.rect(x+dx,y+j+dy,1+if j<12 {j*4/5} else {17-j},1,c);}
            self.line(x+dx+4,y+dy+10,x+dx+9,y+dy+19,3,c);
        }
    }
}

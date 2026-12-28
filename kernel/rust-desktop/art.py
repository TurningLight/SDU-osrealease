from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps, ImageChops
from pathlib import Path
from math import sin
from random import Random
import struct
from itertools import groupby

W,H=1152,720

def sky():  # 构建时先绘制山景，运行时内核只需要解码像素
    r=Random(207)
    stops=[(0,(38,63,132)),(120,(95,116,194)),(242,(232,158,173)),(327,(255,200,144)),(400,(255,162,110)),(455,(180,136,162)),(720,(22,53,105))]
    im=Image.new("RGB",(W,H))
    d=ImageDraw.Draw(im)
    for (a,c),(b,e) in zip(stops,stops[1:]):
        for y in range(a,b):
            t=(y-a)/(b-a)
            d.line((0,y,W,y),tuple(round(x*(1-t)+z*t) for x,z in zip(c,e)))
    for _ in range(170):
        x,y=r.randrange(W),r.randrange(190)
        d.point((x,y),(187,203,248))
    for _ in range(24):
        x,y=r.randrange(-50,W),r.randrange(140,350)
        m=r.randrange(60,300)
        for j in range(10):
            l=r.randrange(8,m)
            t=r.randrange(0,m-l+1)
            u=y+j*0.7
            ImageDraw.Draw(im,'RGBA').line((x+t,u,x+t+l,u-1),(255,213,194,22),2)
    x,y=817,239
    glow=Image.new("L",im.size)
    ImageDraw.Draw(glow).ellipse((x-125,y-125,x+125,y+125),167)
    im=Image.composite(Image.new("RGB",im.size,(255,175,121)),im,glow.filter(ImageFilter.GaussianBlur(86)))
    d=ImageDraw.Draw(im)
    d.ellipse((x-51,y-51,x+51,y+51),'#fff3c4')
    for j,(x,y) in enumerate([(684,174),(708,164),(731,171),(879,207),(897,202)]):
        w=[8,6,4,6,4][j]
        d.line([(x-w,y-2),(x-3,y-2),(x,y+1),(x+3,y-3),(x+w,y-4)],'#4d4876',2)
    def ridge(seed,y,amp,shift):
        z=Random(seed)
        heights=[y+amp*sin(t/125+shift) for t in range(W)]
        for step,gain in [(170,1.0),(66,.44),(26,.25),(11,.14),(4,.065),(1,.02)]:
            vals=[z.uniform(-gain,gain)*amp for _ in range(W//step+2)]
            for t in range(W):
                i=t//step
                heights[t]+=vals[i]+(vals[i+1]-vals[i])*(t%step)/step
        return [round(v) for v in heights]
    def layer(y,c,amp,shift,forest=0):
        h=ridge(y,y,amp,shift)
        d.polygon([(i,v) for i,v in enumerate(h)]+[(W,H),(0,H)],c)
        if forest:
            for i in range(0,W,2):
                pine(i,h[i]+3,r.uniform(.22,1)*forest,c)
    def pine(x,y,h,c):
        d.line((x,y-h*.69,x,y+1),c,max(1,int(h/36)))
        for j in range(10):
            u=y-h+j*h*.08
            a=h*(.028+j*.013)*r.uniform(.7,1.28)
            d.polygon([(x,u),(x-a,u+h*.18),(x,u+h*.14),(x+a,u+h*.18)],c)
    layer(312,'#cf8294',47,1)
    layer(352,'#a46b91',50,1.5)
    layer(389,'#725b8c',49,1)
    layer(427,'#484e80',46,2,13)
    lake=457
    water=ImageOps.flip(im.crop((0,lake-(H-lake),W,lake))).filter(ImageFilter.GaussianBlur(1.6))
    water=Image.blend(water,Image.new('RGB',water.size,'#556caf'),.26)
    for i in range(H-lake):
        row=water.crop((0,i,W,i+1))
        im.paste(ImageChops.offset(row,r.randint(-4,4)),(0,lake+i))
    d=ImageDraw.Draw(im,'RGBA')
    for _ in range(2300):
        x,y=r.randrange(W),r.randrange(lake,H)
        d.line((x,y,x+r.randint(2,55),y),(255,211,212,r.randint(2,45)))
    for _ in range(450):
        y=r.randrange(lake,H)
        x=r.gauss(817,16+(y-lake)/4)
        d.line((x,y,x+r.uniform(2,34),y),(255,207,155,r.randint(16,168)),1)
    d=ImageDraw.Draw(im)
    for side,c,y,scale in [(0,'#354378',442,42),(1,'#283769',414,65),(0,'#1c305e',492,96),(1,'#142849',491,126),(0,'#101f41',574,173)]:
        for t in range(0,850,3):
            x=W-t if side else t
            u=y+.0007*t*t+13*sin(t/62)
            if u>H+60:break
            d.line((x,u,x,H),c,5)
            pine(x,u+4,r.uniform(.25,1)*scale*(1-.00093*t),c)
    for x in [23,72,158,1082,1111,1147]:
        pine(x,754,r.uniform(328,446),'#101f41')
    return im

def sprite(i):  # 每个图标先放大绘制，最后缩小到52×52以平滑边缘
    im=Image.new('RGBA',(256,256))
    d=ImageDraw.Draw(im)
    def pts(a):return [round(x*4) for x in a]
    def box(a,c,r=0):d.rounded_rectangle(pts(a),4*r,c)
    def line(a,c,w):d.line(pts(a),c,4*w,joint='curve')
    def poly(a,c):d.polygon(pts(a),c)
    def dot(a,c):d.ellipse(pts(a),c)
    colors=[('#71dcff','#1267e9'),('#536581','#101938'),('#38d4b1','#007c83'),('#ffb982','#ef5176'),('#ffce68','#e78626'),('#a694ff','#5744cb')]
    a,b=colors[i]
    grad=Image.linear_gradient('L').resize(im.size)
    mask=Image.new('L',im.size)
    ImageDraw.Draw(mask).rounded_rectangle((4,4,251,251),58,255)
    im.paste(ImageOps.colorize(grad,a,b),(0,0),mask)
    d.rounded_rectangle((6,6,249,249),56,outline='#ffffff59',width=3)
    if i==0:
        box((10,16,31,28),'#e5fbff',4)
        box((10,20,54,47),'#e5fbff',4)
        box((10,25,54,49),'#9fe3ff',4)
        line((14,26,50,26),'white',1)
    if i==1:
        line((15,20,26,31,15,42),'#93ffe2',4)
        line((30,43,47,43),'white',4)
    if i==2:
        line((8,33,19,33,25,18,34,47,41,27,45,33,56,33),'white',3)
    if i==3:
        dot((34,13,48,27),'#fff5b4')
        poly((8,46,25,23,44,46),'#fff7eb')
        poly((23,46,40,29,56,46),'#ffdfc1')
    if i==4:
        box((14,10,48,54),'#fffaf1',5)
        for j in range(20,45,8):line((21,j,38,j),'#d6b47b',2)
        poly((26,44,28,36,47,17,54,24,35,43),'#214d96')
        poly((26,44,28,36,35,43),'#7aaeff')
        line((44,21,50,27),'#9cf2ff',2)
    if i==5:
        box((10,21,54,45),'#ffffff',10)
        line((18,33,30,33),'#7351cc',3)
        line((24,27,24,39),'#7351cc',3)
        dot((41,27,46,32),'#ec5282')
        dot((35,34,40,39),'#29b7ac')
    return im.resize((52,52),Image.Resampling.LANCZOS)

def generate(out):
    base=Path(__file__).parent
    target=out/'backdrop.bin'
    if any(not (out/name).exists() or (out/name).stat().st_mtime < Path(__file__).stat().st_mtime for name in ['backdrop.bin','thumbs.bin','icons.bin']):
        im=sky()
        variants=[im,ImageOps.colorize(ImageOps.grayscale(im),'#081b31','#dbfff9','#32a8ae'),ImageOps.colorize(ImageOps.grayscale(im),'#151231','#ffc8a9','#764999')]  # 从同一幅底图生成三套配色，缩略图和桌面共用它们
        buf=bytearray()
        for a in variants:
            raw=memoryview(a.convert('RGBA').tobytes('raw','BGRA')).cast('I')
            for color,group in groupby(raw):
                buf.extend(struct.pack('<II',sum(1 for _ in group),color))  # 连续相同的像素只存重复次数和颜色，减少启动时要映射的数据量
        target.write_bytes(buf)
        (out/'thumbs.bin').write_bytes(b''.join(a.resize((132,84),Image.Resampling.LANCZOS).convert('RGBA').tobytes('raw','BGRA') for a in variants))
        (out/'icons.bin').write_bytes(b''.join(sprite(i).tobytes('raw','BGRA') for i in range(6)))
    letters=''.join(sorted(set(''.join(p.read_text() for p in (base/'src').glob('*.rs'))+'你好中文来自文件系统无法读取命令不存在错误已创建保存按键内容内核执行删除结束显示退出返回用户程序启动运行成功失败输入当前目录名称参数操作使用方法用法键盘方向移动确认取消游戏窗口打开关闭时间帧数卡带闪存画面写入进度存档加载启用时钟把到从请再新一个，。！：？、（）…·—↑↓↵')))
    source=base.parents[1]
    for file in [source/'user/mgba/src/mgba_user.c',source/'labs/support/teaching/playground/move.c']:
        if file.exists():letters+=file.read_text()
    letters=''.join(sorted(set(letters)))  # 源码里的字符去重后再制成字形，注释中的中文也会被收录
    chars=''.join(chr(i) for i in range(32,127))+''.join(c for c in letters if ord(c)>126)
    fonts=[('/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc',14,2),('/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc',15,2),('/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf',14,0),('/usr/share/fonts/truetype/ubuntu/Ubuntu-M.ttf',24,0),('/usr/share/fonts/truetype/ubuntu/Ubuntu-M.ttf',40,0)]
    buf=bytearray()
    for i,(path,size,index) in enumerate(fonts):
        font=ImageFont.truetype(path,size,index=index)
        fallback=ImageFont.truetype(fonts[0][0],14,index=2)
        for c in chars if i<3 else chars[:95]:
            f=fallback if i==2 and ord(c)>126 else font
            l,t,r,b=f.getbbox(c,anchor='ls')
            w,h=max(1,r-l),max(1,b-t)
            tile=Image.new('L',(w,h))
            ImageDraw.Draw(tile).text((-l,-t),c,font=f,fill=255,anchor='ls')
            step=(9 if ord(c)<127 else 18) if i==2 else round(f.getlength(c))
            buf.extend(struct.pack('<IBbbBBB',ord(c),i,l,t,w,h,step))  # 每个字形先存字符编号、字体、偏移、宽高和前进距离，再跟灰度像素
            buf.extend(tile.tobytes())
    (out/'fonts.bin').write_bytes(buf)

import hashlib
import json
import socket
import subprocess
import time
import sys
import struct
import zlib
import tempfile
from pathlib import Path
from PIL import Image

root=Path(__file__).resolve().parents[1]
kernel=root/'build/kernel.elf'
firmware=root.parents[1]/'firmware/opensbi/fw_dynamic.bin'
sys.path.insert(0,str(root))
from launch import platform
folder=root/'build'/f'launch-{time.time_ns()}'
folder.mkdir()
print(folder,flush=True)
uart=folder/'uart.log'
run={'kernel_sha256':hashlib.sha256(kernel.read_bytes()).hexdigest(),'checks':[],'passed':False}
def check(name,condition):
    if not condition: raise AssertionError(name)
    run['checks'].append(name)
    print('PASS',name,flush=True)
def wait(fn,limit=12):
    end=time.monotonic()+limit
    while time.monotonic()<end:
        if fn():return True
        time.sleep(.03)
    return False
def log():return uart.read_text(errors='replace')
def until(marker):
    check(marker,wait(lambda:marker in log()))
def qmp(cmd,**arguments):  # 通过 QMP 给虚拟机发送控制命令，后面的按键和截屏都从这里发出
    stream.write(json.dumps({'execute':cmd,'arguments':arguments}).encode()+b'\n')
    while True:
        item=json.loads(stream.readline())
        if 'error' in item:raise RuntimeError(item)
        if 'return' in item:return item['return']
def screen(name,delay=.26):
    time.sleep(delay)
    dest=folder/(name+'.ppm')
    qmp('screendump',filename=str(dest))
    im=Image.open(dest).convert('RGB')
    im.save(dest.with_suffix('.png'))
    dest.unlink()
    return im
def send(*items):
    qmp('input-send-event',events=[dict(type=t,data=d) for t,d in items])
def move(x,y):
    send(*[('abs',dict(axis=a,value=round(v*32767/m))) for a,v,m in [('x',x,1151),('y',y,719)]])
    time.sleep(.07)
def button(down):
    send(('btn',dict(button='left',down=down)))
    time.sleep(.07)
def click(x,y):
    move(x,y)
    button(True)
    button(False)
def key(name):
    send(*[('key',dict(down=b,key=dict(type='qcode',data=name))) for b in [True,False]])
    time.sleep(.035)
def save():
    send(*[('key',dict(down=b,key=dict(type='qcode',data=k))) for k,b in [('ctrl',True),('s',True),('s',False),('ctrl',False)]])
    time.sleep(.25)
def enter(text):
    for ch in text:key({' ':'spc','-':'minus','.':'dot'}.get(ch,ch))
    key('ret')
    time.sleep(.24)

def verify():
    until('[Luma] boot 0')
    boot=screen('boot',.05)
    check('logo',boot.size==(1152,720) and boot.crop((510,240,640,430)).getextrema()[0][1]>225)
    later=screen('boot-progress',.27)
    check('animation',later.crop((470,447,682,452)).tobytes()!=boot.crop((470,447,682,452)).tobytes())  # 比较两帧进度条区域，检查开机动画确实在变化
    until('[Luma] boot 18')
    until('[Luma] ready')
    desk=screen('desktop')
    check('desktop',desk.size==(1152,720) and len(desk.getcolors(1000000))>2000)
    click(475,670)
    until('[Luma] focus 1')
    enter('cat notes')
    until('[tty] Hello from MiniFS!')
    screen('terminal')
    move(400,204)
    button(True)
    move(205,264)
    button(False)
    until('[Luma] moved 1')
    dragged=screen('drag')
    check('drag title',dragged.getpixel((145,273))==(27,42,73))
    click(655,264)
    until('[Luma] hidden 1 minimized=true')
    check('minimize',screen('minimized').getpixel((145,273))==desk.getpixel((145,273)))  # 最小化后再查原窗口所在位置，应当重新露出背景
    click(105,170)
    enter('demo')
    until('file New demo')
    until('editor open demo bytes=0')
    key('esc')
    click(105,170)
    enter('demo')
    check('duplicate stays in dialog',screen('duplicate').getpixel((99,230))==(255,255,255))
    key('esc')
    click(193,170)
    enter('luma4')
    for ch in 'nots':key(ch)
    key('left')
    key('e')
    key('up')
    key('end')
    key('2')
    click(335,211)
    key('x')
    key('left')
    key('delete')
    key('f12')
    until('unsaved demo')
    screen('unsaved')
    key('esc')
    screen('editing')
    save()
    until('file Write demo bytes=12')
    screen('saved')
    click(773,151)
    enter('keep.txt')
    until('file Write keep.txt bytes=12')
    key('x')
    click(912,106)
    until('unsaved keep.txt')
    click(418,385)
    until('hidden 4 minimized=false')
    key('up')
    files=screen('files')
    check('preview',files.crop((374,284,455,307)).getextrema()[0][0]<80)
    click(276,170)
    for _ in range(4):key('backspace')
    enter('report')
    until('file Rename demo -> report')
    click(475,670)
    enter('cat report')
    until('[tty] luma42')
    until('[tty] notes')
    click(154,129)
    click(365,170)
    key('esc')
    click(365,170)
    click(520,380)
    until('file Delete report')
    key('f2')
    enter('cat report')
    until('[tty] cat: file not found')
    enter('cat notes')
    check('recovery',log().count('[tty] Hello from MiniFS!')>=2)
    key('tab')
    check('window cycling',screen('cycled').getpixel((771,335))==(37,134,255))
    click(607,675)
    until('[Luma] focus 3')
    click(567,323)
    until('[Luma] wallpaper 1')
    green=screen('wallpaper')
    check('theme',green.getpixel((770,120))!=desk.getpixel((770,120)))
    click(805,236)
    until('[Luma] hidden 3 minimized=false')
    click(543,669)
    key('f3')
    monitor=screen('monitor',1.14)
    until('[Luma] monitor free=')
    check('chart',any(color==(0,162,151) for count,color in monitor.crop((765,465,1090,525)).getcolors(10000)))
    click(737,667)
    until('[tty] oslab> play move')
    game=screen('game',.4)
    check('foreground app',game.size==(64,64) and game.getpixel((19,27))==(64,220,225))
    key('right')
    check('app key routing',screen('move').getpixel((27,27))==(64,220,225))  # 方向键后检查新位置的像素，确认按键交给了前台应用
    key('esc')
    check('back to desktop',screen('resumed',.5).size==(1152,720))
    enter('mgba pokemon.gba --frames 5')
    until('已把 Flash 写回 MiniFS')
    check('live resources','tasks=2 queues=1' in log() and 'tasks=1 queues=1' in log())
    check('mGBA returned',screen('restored',.5).size==(1152,720))
    key('f1')
    move(660,550)
    screen('workspace')
    key('f2')
    key('f1')
    key('n')
    enter('wide.txt')
    until('editor open wide.txt bytes=0')
    for _ in range(20):
        for _ in range(60):key('w')
        key('ret')
    key('backspace')
    key('z')
    save()
    until('file Write wide.txt bytes=1220')
    screen('long-text')
    key('esc')
    key('f2')
    enter('mv notes diary')
    enter('cat diary')
    check('terminal rename',wait(lambda:log().count('[tty] Hello from MiniFS!')>=3))
    click(1120,20)
    finish()

def finish():
    until('[Luma] shutdown free=40925 dma=0 tasks=0 queues=0')
    check('clean shutdown',proc.wait(8)==0 and 'panic' not in log() and not (folder/'stderr.log').stat().st_size)
    check('separate from labs','@@OSLAB-JUDGE' not in log())  # 桌面专项独立验收，不计入课程实验统计

def boot(tag,test):
    global uart,proc,stream
    uart=folder/(tag+'uart.log')
    with uart.open('wb') as out,(folder/'stderr.log').open('ab') as err:
        addr=str(Path(tmp)/(tag+'control.sock'))
        cmd=['qemu-system-riscv64',*[s.replace('@KERNEL_ELF@',str(kernel)).replace('@OPENSBI_FW_DYNAMIC@',str(firmware)) for s in platform(disk)],'-qmp',f'unix:{addr},server=on,wait=off']
        run[tag+'argv']=cmd
        proc=subprocess.Popen(cmd,stdin=subprocess.DEVNULL,stdout=out,stderr=err)
        try:
            with socket.socket(socket.AF_UNIX) as sock:
                sock.settimeout(8)
                assert wait(lambda:Path(addr).exists())
                sock.connect(addr)
                with sock.makefile('rwb',buffering=0) as stream:
                    assert 'QMP' in json.loads(stream.readline())
                    qmp('qmp_capabilities')
                    test()
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(8)
            run[tag+'exit_code']=proc.returncode
            if proc.returncode:print(log()[-900:])

def snapshot():  # 直接解析测试镜像里的快照，核对实际落盘的文件内容
    raw=disk.read_bytes()
    banks=[]
    for pos in (0,len(raw)//2):
        magic,gen,n,crc,hcrc=struct.unpack_from('<8sQIII',raw,pos)
        data=raw[pos+512:pos+512+n]
        if magic==b'LUMAFS01' and zlib.crc32(raw[pos:pos+24])==hcrc and zlib.crc32(data)==crc:
            banks.append((gen,pos,data))
    gen,pos,data=max(banks)
    files={}
    off=4
    for _ in range(int.from_bytes(data[:4],'little').bit_count()):
        n=data[off]
        name=data[off+1:off+1+n].decode()
        size=struct.unpack_from('<I',data,off+1+n)[0]
        off+=5+n
        if name:files[name]=(data[off:off+size],pos+512+off)
        off+=size
    assert off==len(data)
    return gen,pos,files

def fixture():
    gen,pos,files=snapshot()
    check('multiline save as and discard',files['keep.txt'][0]==b'luma42\nnotes')
    check('text above 1 KiB',files['wide.txt'][0]==(b'w'*60+b'\n')*19+b'w'*60+b'z')
    check('first disk contents',files['diary'][0]==b'Hello from MiniFS!\n' and not {'notes','demo','report'}&files.keys())
    raw=bytearray(disk.read_bytes())
    flash,addr=files['pokemon.sav']
    check('128 KiB Flash',len(flash)==len(sample))
    raw[addr:addr+len(sample)]=sample
    n=struct.unpack_from('<I',raw,pos+16)[0]
    struct.pack_into('<I',raw,pos+20,zlib.crc32(raw[pos+512:pos+512+n]))
    struct.pack_into('<I',raw,pos+24,zlib.crc32(raw[pos:pos+24]))
    disk.write_bytes(raw)
    return gen

def restart():
    until(f'restored generation={version} fallback=false')
    until('[Luma] ready')
    key('down')
    key('down')
    click(676,673)
    until('editor open wide.txt bytes=1220')
    key('pgdn')
    screen('long-reopened')
    key('esc')
    key('up')
    key('ret')
    until('editor open keep.txt bytes=12')
    reopened=screen('reopened')
    check('second line rendered',reopened.crop((287,200,335,220)).getextrema()[0][0]<80)
    key('end')
    key('3')
    click(870,149)
    until('file Write keep.txt bytes=13')
    key('esc')
    key('f2')
    enter('cat keep.txt')
    until('[tty] luma423')
    until('[tty] notes')
    enter('cat diary')
    until('[tty] Hello from MiniFS!')
    enter('cat notes')
    until('[tty] cat: file not found')
    key('f5')
    key('x')
    key('f2')
    enter('mv keep.txt final.txt')
    key('f5')
    save()
    until('editor conflict keep.txt')
    screen('conflict')
    click(912,106)
    click(418,385)
    key('f2')
    enter('mgba')
    until('卡带使用 128 KiB Flash')
    until('Enter 对应 Start')
    check('mGBA active before Esc',wait(lambda:screen('flash-active',.15).size==(240,160)))
    key('esc')
    until('已把 Flash 写回 MiniFS')
    until(f'synced generation={version+3} ')
    until('[Luma] pokemon.sav synced')
    screen('save-return')
    enter('touch later')
    until(f'synced generation={version+4} ')
    key('f12')
    finish()

def recover():
    until(f'restored generation={version+3} fallback=true')
    until('[Luma] ready')
    key('f2')
    enter('cat later')
    until('[tty] cat: file not found')
    enter('cat diary')
    until('[tty] Hello from MiniFS!')
    screen('recovered')
    enter('exit')
    finish()

with tempfile.TemporaryDirectory() as tmp:
    disk=Path(tmp)/'files.img'
    sample=bytearray(b'\xff'*131072)
    for i in range(0,len(sample),4096):
        sample[i:i+16]=hashlib.sha256(str(i).encode()).digest()[:16]
    run['fixture_sha256']=hashlib.sha256(sample).hexdigest()
    try:
        boot('',verify)
        version=fixture()
        boot('restart-',restart)
        gen,pos,files=snapshot()
        run['saved_sha256']=hashlib.sha256(files['pokemon.sav'][0]).hexdigest()
        check('mGBA loaded and rewrote exact nonblank Flash',gen==version+4 and files['pokemon.sav'][0]==sample)  # 核对再次启动后读写的存档逐字节一致，避免空白样本也能通过
        check('changed file protected',files['final.txt'][0]==b'luma423\nnotes' and 'keep.txt' not in files)
        check('new shell file persisted','later' in files)
        raw=bytearray(disk.read_bytes())
        raw[pos+555]^=1  # 只在测试镜像里改动新快照的一个字节，下一次启动应恢复上一份
        disk.write_bytes(raw)
        boot('fallback-',recover)
        run['passed']=True
    finally:
        (folder/'launch.json').write_text(json.dumps(run,indent=2,ensure_ascii=False)+'\n')
        if not run['passed']:print(log()[-900:])

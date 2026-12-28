import json
import os
import sys
import tempfile
import tomllib
from pathlib import Path

root=Path(__file__).resolve().parent
size=4*1024*1024
def platform(path):
    path.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    if not path.exists():
        with tempfile.NamedTemporaryFile(dir=path.parent) as f:
            f.write(b'LUMANEW1')  # 只给新盘写初始化标记，内核靠它区分新盘和损坏的旧盘
            f.flush()
            f.truncate(size)
            os.fsync(f.fileno())
            os.link(f.name,path)
    if not path.is_file() or path.is_symlink() or path.stat().st_size!=size:  # 大小或类型不对就停止，不能把已有文件截断重建
        raise ValueError(f'Luma 数据盘大小或类型异常，已停止启动并保留原文件 {path}')
    args=tomllib.loads((root/'config/qemu.toml').read_text())['argv']
    drive='if=none,id=luma,format=raw,cache=writeback,file='+str(path).replace(',',',,')
    return args+['-drive',drive,'-device','virtio-blk-device,drive=luma']  # 将镜像作为 VirtIO 块设备挂给 QEMU，桌面按扇区访问

if __name__=='__main__':
    sys.path.insert(0,str(root.parent/'rust-kernel/tools'))
    import qemu
    disk=Path.home()/'.local/share/luma/files.img'  # 镜像放在用户目录，关闭虚拟机后仍能在下次启动时找到
    with tempfile.TemporaryDirectory() as tmp:
        config=Path(tmp)/'config'
        config.mkdir()
        (config/'qemu.toml').write_text('argv = '+json.dumps(platform(disk),ensure_ascii=False))
        raise SystemExit(qemu.main('run',project=Path(tmp)))

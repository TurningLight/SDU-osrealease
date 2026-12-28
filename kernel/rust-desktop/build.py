from pathlib import Path
import sys
import os

here = Path(__file__).resolve().parent
stable = here.parent / 'rust-kernel'
sys.path.insert(0, str(stable / 'tools'))
import build as kernel
from art import generate

if __name__ == '__main__':
    os.chdir(here)
    os.environ.pop('OSLAB_APP', None)
    for name in ['boot', 'config', 'lib', 'kernel.ld', 'Cargo.toml', 'Cargo.lock', '.cargo', 'rust-toolchain.toml']:
        link = here / name
        if not link.exists():
            link.symlink_to(Path('..') / stable.name / name)  # 只链接课程工程的公共文件，桌面的 src 和 build 仍放在自己目录里
        if link.resolve() != (stable / name).resolve():  # 已有链接必须指向预期位置，防止构建时混用其他版本
            raise ValueError(name)
    out = here / 'build'
    out.mkdir(exist_ok=True)
    (out / 'kernel.elf').unlink(missing_ok=True)
    generate(out)  # 先生成壁纸、字形和图标，screen.rs 编译时直接嵌入这些字节
    kernel.PROJECT = here
    sys.argv = ['build', '--build-dir', str(out), '--kernel', str(out / 'kernel.elf')]  # 单独指定桌面的输出目录和 ELF，保留课程版的运行文件
    raise SystemExit(kernel.main())

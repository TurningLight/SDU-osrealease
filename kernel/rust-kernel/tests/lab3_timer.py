import json
from pathlib import Path
import re
import subprocess
import sys

from lab2_foundations import check_practice


root = Path(__file__).resolve().parents[1]

# /*
# 探针给寄存器设置已知值，在中断前后对照；
# 脚本再核对轮数、中断原因、时间间隔和恢复记录
# */

def check_timer(raw):
    for round, entry_sie in [(1, 0), (2, 1), (3, 0)]:  # 三轮的入口中断开关分别为关、开、关，退出时要恢复各自的状态
        assert raw.count(f"[LAB3 timer] round={round} before: ticks=0") == 1
        events = re.findall(
            rf"\[LAB3 timer\] round={round} tick=(\d+) cause=(0x[0-9a-f]+) spp=(\d+) "
            r"sp=(0x[0-9a-f]+) pc=(0x[0-9a-f]+) elapsed=(\d+)", raw
        )
        assert len(events) == 3
        previous = 0
        for index, (tick, cause, spp, sp, pc, elapsed) in enumerate(events, 1):
            assert int(tick) == index and int(cause, 16) == 0x8000000000000005 and spp == "1"  # 最高位表示中断，低位5表示监管态时钟，spp 为1说明来自内核
            assert int(sp, 16) % 16 == 0 and int(pc, 16) % 2 == 0
            assert int(elapsed) >= previous + 10000  # 对照上一次的时间，排除三次中断挤在同一个时刻
            previous = int(elapsed)
        assert (
            f"[LAB3 timer] round={round} after: ticks=3 pending=0 restored=true quiet=true entry_sie={entry_sie}"
        ) in raw
    assert "[LAB3 registers] PASS gpr=31 stack_guards=2 timer_in_probe=true" in raw
    assert "[LAB3 timeout] PASS ticks=0 recovered=true restored=true" in raw  # 故意不投递中断，这一轮计数为0且能恢复现场才通过
    assert "[LAB3 timer] PASS" in raw


if __name__ == "__main__":
    proc = subprocess.run(
        [sys.executable, "-B", "tools/judge.py", "--lab", "1", "--lab", "2", "--timeout", "30"],
        cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=45,
    )
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab3-run.log").write_text(output)
    assert proc.returncode == 0, output[-4000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    raw = (session / "uart.log").read_text()
    check_practice(raw, summary, root.parents[1])
    check_timer(raw)
    assert not any(result["lab"] == 3 for result in summary["results"])
    launch = json.loads((session / "launch.json").read_text())
    assert launch["exit_code"] == 0 and launch["guest_shutdown"] and launch["stop_reason"] is None
    assert not launch["input_errors"] and not launch["observer_errors"]
    assert not (session / "stderr.log").read_bytes()
    result = {
        "status": "PASS", "scope": "lab3 S-mode timer only", "launch": session.name,
        "kernel_sha256": launch["kernel_sha256"], "timer_rounds": 3, "timer_interrupts": 9,
        "integer_registers_checked": 31, "stack_guards_checked": 2,
        "initial_sie_states": [0, 1], "timeout_recovery": True,
        "regression": {"lab1_cases": 6, "lab2_cases": 11, "records": 18},
    }
    (root / "build/lab3-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print("PASS S-mode timer, registers, stack, SIE restoration and timeout recovery")
    print("PASS regression LAB1+LAB2: 17 cases, 18 records; user cases checked by lab4_memory.py")
    print(f"Launch: {session.name}")

from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import sys

from lab2_foundations import check_practice
from lab3_timer import check_timer


root = Path(__file__).resolve().parents[1]


if __name__ == "__main__":
    command = [sys.executable, "-B", "tools/judge.py"]
    for lab in range(1, 12):
        command.extend(["--lab", str(lab)])
    command.extend(["--timeout", "900"])
    proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=925)
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab11-run.log").write_text(output)
    assert proc.returncode == 0, output[-5000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    launch = json.loads((session / "launch.json").read_text())
    raw = (session / "uart.log").read_text()
    assert summary["passed"] and not summary["run_errors"]
    records = [r for r in summary["records"] if r["lab"] <= 11]
    assert len(summary["results"]) == 142 and len(records) == 194
    for lab, cases, count in [(1, 6, 6), (2, 11, 12), (3, 6, 6), (4, 10, 16), (5, 19, 26), (6, 5, 5), (7, 7, 14), (8, 6, 12), (9, 46, 46), (10, 10, 20), (11, 16, 31)]:
        selected = [r for r in summary["results"] if r["lab"] == lab]
        observed = [r for r in records if r["lab"] == lab]
        assert len(selected) == cases and len(observed) == count
        assert all(r["status"] == "PASS" and r["complete"] and not r["coverage_missing"] for r in selected)
        assert all(r["status"] == "PASS" for r in observed)
    abi = [r for r in records if r["case_id"] == "vm.bad-pointer"]
    assert {(r["variant"], r["phase"]) for r in abi} == {("default", "main"), ("C", "abi"), ("Rust", "abi")}
    oom = [r for r in records if r["case_id"] == "elf.oom-rollback"]
    assert Counter((r["variant"], r["phase"]) for r in oom) == Counter(
        (language, phase) for language in ["C", "Rust"] for phase in ["main", "zero-free", "fifteen-free"]
    )
    queue_records = [r for r in records if r["lab"] == 8]
    assert Counter((r["variant"], r["phase"]) for r in queue_records) == Counter({("C", "main"): 6, ("Rust", "main"): 6})
    filesystem = [r for r in records if r["lab"] == 9]
    assert Counter(r["group"].rsplit("/", 1)[-1] for r in filesystem) == Counter({"mount": 26, "minifs": 8, "minifs-interop": 1, "extensions": 11})
    spawning = [r for r in records if r["lab"] == 10]
    assert Counter(r["group"].rsplit("/", 1)[-1] for r in spawning) == Counter({"app-abi": 4, "spawn": 12, "completion": 4})
    assert Counter(r["variant"].lower() for r in spawning) == Counter({"c": 10, "rust": 10})
    integration = [r for r in records if r["lab"] == 11]
    assert Counter(r["group"].rsplit("/", 1)[-1] for r in integration) == Counter({"concurrency": 1, "lifecycle": 18, "shell-file": 3, "shell-recovery": 4, "soak": 5})
    assert {r["variant"] for r in integration if r["case_id"] == "shell.file-roundtrip"} == {"roundtrip", "modes-scroll", "capacity"}  # 文件编辑要覆盖普通读写、滚动和容量边界三组情况
    check_practice(raw, summary, root.parents[1])
    check_timer(raw)
    for marker in [
        "[LAB4 pages] PASS free=40925 unique exhaustion reuse reservations",
        "[LAB3 user] completed free=40925",
        "[LAB4 Sv39] completed free=40925",
        "[LAB4 contract] PASS invalid ownership zeroed atomic_outputs csr_restore free=40925",
        "[LAB4 isolation] PASS kernel=65,66 user=65,66 distinct=true",
        "[hello] join=0 reason=1 status=0",
        "[cat] join=0 reason=1 status=2",
        "[LAB5 practice] PASS hello=0 cat=2 free=40925",
        "[LAB5 ELF] completed free=40925",
        "[LAB5 contract] PASS parser unaligned_input owned_copy write_errors exit_low8 join_once free=40925",
        "[LAB6 practice] PASS heap sbrk free=40925",
        "[LAB6 pause] PASS byte=90 resumed=true free=40925",
        "[LAB6 brk] completed free=40925",
        "[LAB6 yield] PASS rounds=2 gpr=31 csr=true resumed_exit=7 free=40925",
        "[LAB11 lifecycle] completed free=40925",
        "[LAB11 applications] completed free=40925",
        "[LAB11 soak] completed free=40925",
        "[LAB10 spawn] completed free=40925",
        "[LAB10 contract] PASS rollback=elf,oom,slots ids=true join=true trap=true cancel_epoch=true owner_exit=true free=40925",
        "[LAB10 shell] PASS scripted=true status=0 free=40925",
        "[LAB9 mount] PASS course_cat_elf=true free=40925",
        "[LAB9 practice] PASS files files-rw cat-notes bytes=19 free=40925",
        "[LAB9 extensions] PASS ls stat rename bytes=19 free=40925",
        "[LAB9 MiniFS] completed free=40925",
        "[LAB9 contract] PASS layout_atomic=true odd=true scattered=true readonly=true capacity=8192 zero=true unmounted=-2 free=40925",
        "[LAB8 practice] PASS FIFO ping-pong free=40925",
        "[LAB8 queue] completed free=40925 active=0",
        "[LAB8 contract] PASS wake_revalidate readonly=-14 stale=-43 intact=true zero_binary=true free=40925",
        "[LAB7 cooperative] PASS free=40925",
        "[LAB7 contract] PASS slots=8 args=32 bytes=4096 handoff=-9 nul=1 time_rounding=true csr=true free=40925",
    ]:
        assert raw.count(marker) == 1, marker
    assert re.search(r"\[LAB7 scheduler\] completed timer_interrupts=[1-9]\d*", raw)
    assert raw.count("[timer] join=0 reason=1 status=0") == 2
    assert raw.count("[sleep] join=0 reason=1 status=0") == 2
    sleeps = re.findall(r"actual_sleep_ticks=(\d+)", raw)
    assert len(sleeps) == 4 and all(int(n) >= 2000000 for n in sleeps), sleeps
    normalized = raw.replace("\r\n", "\n")
    shell = normalized.split("[LAB10 shell] begin\n")[1].split("[LAB10 shell] end\n")[0]
    expected_shell = ("oslab> \noslab> ca notes\nshell: program not found (-2)\n"
                      "oslab> cat notes\nHello from MiniFS!\noslab> rm notes\n"
                      "oslab> cat notes\ncat: file not found\noslab> exit\n")
    assert shell == expected_shell, repr(shell)
    for label in ["write", "direct-join"]:
        text = normalized.split(f"[LAB5 {label}] begin\n")[1].split(f"[LAB5 {label}] end\n")[0]
        assert text == "[IO5]\n", repr(text)
    children = re.findall(r"^SOAK_ID ([CR]) run=(\d+) cycle=(\d+) task_id=(\d+)$", normalized, re.MULTILINE)
    assert len(children) == 2048
    assert len({int(row[3]) for row in children}) == 2048  # 总条数正确还不够，2048个子任务号也必须互不重复
    assert all(0 < int(row[3]) < 1 << 63 for row in children)
    assert Counter((language, int(run), int(cycle)) for language, run, cycle, _ in children) == Counter(  # 按语言、轮次和循环编号比对，避免重复一轮掩盖缺失的一轮
        (language, run, cycle) for language in ["C", "R"] for run in range(4) for cycle in range(256)
    )
    terminal = False
    count = 0
    for line in normalized.splitlines():
        if line == "SOAK child terminal":
            assert not terminal
            terminal = True
        elif line.startswith("SOAK_ID "):
            assert terminal  # 每个任务号前都要有对应的结束标记，不能连续报两个编号
            terminal = False
            count += 1
    assert count == 2048 and not terminal
    counters = [int(re.search(rf"\[OSLAB JUDGE FACT\] {name}=(\d+)", raw).group(1)) for name in ["C_first", "C_last", "Rust_lines"]]
    assert counters[1] > counters[0] > 0 and counters[2] >= 2
    for n in range(3):
        assert normalized.count(f"CONCURRENT ACTOR_{n}\n") == 1
    values = 0
    attempts = {}
    baseline = {}
    for line in raw.splitlines():
        if line.startswith("@@OSLAB-JUDGE "):
            event = json.loads(line.removeprefix("@@OSLAB-JUDGE "))
            if event.get("event") == "begin":
                attempts[event["attempt"]] = event["case_id"]
            if event.get("event") == "check":
                assert event["expected"] == event["actual"], event  # 逐条比较公开检查值，失败时保留原始事件方便定位
                values += 1
                if attempts.get(event["attempt"]) == "soak.same-run-resource-baseline" and event["check_id"].startswith("baseline."):
                    baseline[event["check_id"]] = event["actual"]
    assert all(baseline.get(f"baseline.{name}", 0) > 0 for name in ["pages", "queues", "tasks"])
    assert "Kernel panic:" not in raw
    assert launch["exit_code"] == 0 and launch["guest_shutdown"] and launch["stop_reason"] is None
    assert not launch["input_errors"] and not launch["observer_errors"] and launch["pending_inputs"] == 0
    assert not (session / "stderr.log").read_bytes()
    result = {
        "status": "PASS", "scope": "LAB1-LAB11 complete, including LAB4 input ABI and all LAB9 extensions",
        "launch": session.name, "kernel_sha256": launch["kernel_sha256"],
        "cases": 142, "records": 194, "checked_values": values,
        "lab4": {"cases": 10, "records": 16, "abi_complete": True},
        "lab7": {"cases": 7, "records": 14, "sleep_ticks": list(map(int, sleeps))},
        "lab8": {"cases": 6, "records": 12, "completion_notifications_complete": True},
        "lab9": {"basic_cases": 35, "extension_cases": 11, "records": 46},
        "lab10": {"cases": 10, "records": 20, "shell_script": ["empty", "ca notes", "cat notes", "rm notes", "cat notes", "exit"]},
        "lab11": {"cases": 16, "records": 31, "soak_children": 2048, "unique_child_ids": 2048, "concurrency_observations": counters, "same_run_baseline": baseline},
        "additional": ["editor-screen-and-file-oracles", "shell-error-recovery", "lifecycle-integration", "2048-child-soak", "spawn-rollback-elf-oom-slots", "spawn-id-preservation", "active-join", "trap-completion", "cancel-read-epoch", "owner-exit-input", "minifs-layout-rollback", "minifs-scattered-pages", "minifs-readonly-rollback", "minifs-slot-capacity", "minifs-zero-length", "mq-wake-revalidation", "mq-readonly-destination", "mq-ready-delete-reuse", "mq-zero-and-binary-payload", "eight-task-capacity", "argv-boundaries", "sleep-rounding", "stdin-handoff", "nul-short-read", "csr-restoration"],
        "free_pages_after": 40925, "remaining_cases": [],
    }
    (root / "build/lab11-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(f"PASS LAB11: 16 cases, 31 records; LAB1-LAB11: 142 cases, 194 records, {values} checked values")
    print("PASS 2048 distinct child IDs and completions; editor, recovery, concurrency and resource baselines")
    print(f"Launch: {session.name}")

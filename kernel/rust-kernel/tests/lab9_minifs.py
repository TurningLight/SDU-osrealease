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
    for lab in range(1, 10):
        command.extend(["--lab", str(lab)])
    command.extend(["--timeout", "240"])
    proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=265)
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab9-run.log").write_text(output)
    assert proc.returncode == 0, output[-5000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    launch = json.loads((session / "launch.json").read_text())
    raw = (session / "uart.log").read_text()
    assert summary["passed"] and not summary["run_errors"]
    records = [r for r in summary["records"] if r["lab"] <= 9]
    assert len(summary["results"]) == 116 and len(records) == 143
    for lab, cases, count in [(1, 6, 6), (2, 11, 12), (3, 6, 6), (4, 10, 16), (5, 19, 26), (6, 5, 5), (7, 7, 14), (8, 6, 12), (9, 46, 46)]:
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
    for label in ["write", "direct-join"]:
        text = normalized.split(f"[LAB5 {label}] begin\n")[1].split(f"[LAB5 {label}] end\n")[0]
        assert text == "[IO5]\n", repr(text)
    values = 0
    for line in raw.splitlines():
        if line.startswith("@@OSLAB-JUDGE "):
            event = json.loads(line.removeprefix("@@OSLAB-JUDGE "))
            if event.get("event") == "check":
                assert event["expected"] == event["actual"], event
                values += 1
    assert "Kernel panic:" not in raw
    assert launch["exit_code"] == 0 and launch["guest_shutdown"] and launch["stop_reason"] is None
    assert not launch["input_errors"] and not launch["observer_errors"] and launch["pending_inputs"] == 0
    assert not (session / "stderr.log").read_bytes()
    result = {
        "status": "PASS", "scope": "LAB1-LAB9 complete, including LAB4 input ABI and all LAB9 extensions",
        "launch": session.name, "kernel_sha256": launch["kernel_sha256"],
        "cases": 116, "records": 143, "checked_values": values,
        "lab4": {"cases": 10, "records": 16, "abi_complete": True},
        "lab7": {"cases": 7, "records": 14, "sleep_ticks": list(map(int, sleeps))},
        "lab8": {"cases": 6, "records": 12, "completion_notifications_deferred_to": 10},
        "lab9": {"basic_cases": 35, "extension_cases": 11, "records": 46},
        "additional": ["minifs-layout-rollback", "minifs-scattered-pages", "minifs-readonly-rollback", "minifs-slot-capacity", "minifs-zero-length", "mq-wake-revalidation", "mq-readonly-destination", "mq-ready-delete-reuse", "mq-zero-and-binary-payload", "eight-task-capacity", "argv-boundaries", "sleep-rounding", "stdin-handoff", "nul-short-read", "csr-restoration"],
        "free_pages_after": 40925, "remaining_cases": [],
    }
    (root / "build/lab9-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(f"PASS LAB9: 35 basic + 11 extension cases, 46 records; LAB1-LAB9: 116 cases, 143 records, {values} checked values")
    print("PASS LAB4 complete 16/16 records; scheduler, message queue and MiniFS contracts")
    print(f"Launch: {session.name}")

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
    for lab in range(1, 7):
        command.extend(["--lab", str(lab)])
    for phase in ["main", "zero-free", "fifteen-free"]:
        command.extend(["--phase", phase])
    command.extend(["--timeout", "90"])
    proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=110)
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab6-run.log").write_text(output)
    assert proc.returncode == 0, output[-5000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    summary["records"] = [r for r in summary["records"] if r["lab"] <= 6 and r["phase"] != "abi"]
    launch = json.loads((session / "launch.json").read_text())
    raw = (session / "uart.log").read_text()
    assert summary["passed"] and not summary["run_errors"]
    assert len(summary["results"]) == 57 and len(summary["records"]) == 69
    for lab, cases, records in [(1, 6, 6), (2, 11, 12), (3, 6, 6), (4, 10, 14), (5, 19, 26), (6, 5, 5)]:
        selected = [r for r in summary["results"] if r["lab"] == lab]
        observed = [r for r in summary["records"] if r["lab"] == lab]
        assert len(selected) == cases and len(observed) == records
        assert all(r["status"] == "PASS" and r["complete"] for r in selected)
        assert all(r["status"] == "PASS" for r in observed)
    gaps = {r["case_id"]: r["coverage_missing"] for r in summary["results"] if r["coverage_missing"]}
    assert gaps in ({}, {"vm.bad-pointer": ["C/abi", "Rust/abi"]})
    oom = [r for r in summary["records"] if r["case_id"] == "elf.oom-rollback"]
    assert Counter((r["variant"], r["phase"]) for r in oom) == Counter(
        (language, phase) for language in ["C", "Rust"] for phase in ["main", "zero-free", "fifteen-free"]
    )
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
        "[heap] 零字节数 8192，写入后首尾读回 90 和 165",
        "[heap] 归还后重新申请，零字节数 8192",
        "[LAB6 practice] PASS heap sbrk free=40925",
        "[LAB6 brk] PASS bytes pages zeroed shrink conflict isolated free=40925",
        "[LAB6 pause] PASS byte=90 resumed=true free=40925",
        "[LAB6 brk] completed free=40925",
        "[LAB6 yield] PASS rounds=2 gpr=31 csr=true resumed_exit=7 free=40925",
    ]:
        assert raw.count(marker) == 1, marker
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
    assert not launch["input_errors"] and not launch["observer_errors"]
    assert not (session / "stderr.log").read_bytes()
    result = {
        "status": "PASS", "scope": "LAB1-LAB6, all LAB5 and LAB6 phases; LAB4 main selection; ABI coverage is checked by lab7_scheduler.py",
        "launch": session.name, "kernel_sha256": launch["kernel_sha256"],
        "cases": 57, "records": 69, "checked_values": values,
        "lab5": {"loader_cases": 15, "recovery_cases": 4, "records": 26, "oom_free_pages": [1, 0, 15]},
        "lab6": {"cases": 5, "records": 5, "heap_bytes_zeroed": 8192, "yield_rounds": 2, "preserved_registers": 31, "csr_preserved": True, "free_pages_after": 40925},
        "practice": {"hello_status": 0, "cat_status": 2, "heap_status": 0, "pause_status": 0},
        "additional": ["parser-boundaries", "unaligned-input", "owned-input-copy", "no-partial-write", "exit-low8", "join-once"],
        "deferred_until_lab7": gaps,
    }
    (root / "build/lab6-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(f"PASS LAB6: 5 cases, 5 records; LAB1-LAB6: 57 cases, 69 records, {values} checked values")
    print("PASS brk, yield/resume and register/CSR checks; LAB4 ABI complete" if not gaps else "PASS brk checks; LAB4 ABI pending")
    print(f"Launch: {session.name}")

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
    for lab in range(1, 6):
        command.extend(["--lab", str(lab)])
    for phase in ["main", "zero-free", "fifteen-free"]:
        command.extend(["--phase", phase])
    command.extend(["--timeout", "90"])
    proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=110)
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab5-run.log").write_text(output)
    assert proc.returncode == 0, output[-5000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    summary["records"] = [r for r in summary["records"] if r["lab"] <= 5 and r["phase"] != "abi"]
    launch = json.loads((session / "launch.json").read_text())
    raw = (session / "uart.log").read_text()
    assert summary["passed"] and not summary["run_errors"]
    assert len(summary["results"]) == 52 and len(summary["records"]) == 64
    for lab, cases, records in [(1, 6, 6), (2, 11, 12), (3, 6, 6), (4, 10, 14), (5, 19, 26)]:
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
        "status": "PASS", "scope": "LAB1-LAB5, all LAB5 phases; LAB4 main selection; ABI coverage is checked by lab7_scheduler.py",
        "launch": session.name, "kernel_sha256": launch["kernel_sha256"],
        "cases": 52, "records": 64, "checked_values": values,
        "lab5": {"loader_cases": 15, "recovery_cases": 4, "records": 26, "oom_free_pages": [1, 0, 15]},
        "practice": {"hello_status": 0, "cat_status": 2, "free_pages_after": 40925},
        "additional": ["parser-boundaries", "unaligned-input", "owned-input-copy", "no-partial-write", "exit-low8", "join-once"],
        "deferred_until_lab7": gaps,
    }
    (root / "build/lab5-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(f"PASS LAB5: 19 cases, 26 records; LAB1-LAB5: 52 cases, 64 records, {values} checked values")
    print("PASS ELF parser, task lifecycle and write atomicity; LAB4 ABI complete" if not gaps else "PASS ELF checks; LAB4 ABI pending")
    print(f"Launch: {session.name}")

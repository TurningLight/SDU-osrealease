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
    for lab in range(1, 5):
        command.extend(["--lab", str(lab)])
    command.extend(["--phase", "main", "--timeout", "90"])
    proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=110)
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab4-run.log").write_text(output)
    assert proc.returncode == 0, output[-5000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    summary["records"] = [r for r in summary["records"] if r["lab"] <= 4 and r["phase"] == "main"]
    launch = json.loads((session / "launch.json").read_text())
    raw = (session / "uart.log").read_text()
    assert summary["passed"] and not summary["run_errors"]
    assert len(summary["results"]) == 33 and len(summary["records"]) == 38
    for lab, cases, records in [(1, 6, 6), (2, 11, 12), (3, 6, 6), (4, 10, 14)]:
        selected = [r for r in summary["results"] if r["lab"] == lab]
        recorded = [r for r in summary["records"] if r["lab"] == lab]
        assert len(selected) == cases and len(recorded) == records
        assert all(r["status"] == "PASS" and r["complete"] for r in selected)
        assert all(r["status"] == "PASS" and r["phase"] == "main" for r in recorded)
    previous = dict(summary)
    previous["results"] = [r for r in summary["results"] if r["lab"] in [1, 2]]
    previous["records"] = [r for r in summary["records"] if r["lab"] in [1, 2]]
    check_practice(raw, previous, root.parents[1])
    check_timer(raw)
    trap_cases = {r["case_id"] for r in summary["results"] if r["lab"] == 3}
    assert trap_cases == {"trap.registers", "trap.sepc", "trap.scause", "trap.bad-syscall", "trap.continuous", "trap.s-timer"}
    gaps = {r["case_id"]: r["coverage_missing"] for r in summary["results"] if r["coverage_missing"]}
    assert gaps in ({}, {"vm.bad-pointer": ["C/abi", "Rust/abi"]})
    checks = []
    for line in raw.splitlines():
        if line.startswith("@@OSLAB-JUDGE "):
            event = json.loads(line.removeprefix("@@OSLAB-JUDGE "))
            if event.get("event") == "check":
                checks.append(event)
                assert event["expected"] == event["actual"], event
    assert checks
    for marker in [
        "[LAB4 pages] before free=40925",
        "[LAB4 pages] PASS free=40925 unique exhaustion reuse reservations",
        "[LAB3 user] completed free=40925",
        "[LAB4 Sv39] completed free=40925",
        "[LAB4 contract] PASS invalid ownership zeroed atomic_outputs csr_restore free=40925",
        "[LAB4 isolation] PASS kernel=65,66 user=65,66 distinct=true",
    ]:
        assert raw.count(marker) == 1
    assert "DEFERRED: requires lab4" not in raw and "Kernel panic:" not in raw
    assert launch["exit_code"] == 0 and launch["guest_shutdown"] and launch["stop_reason"] is None
    assert not launch["input_errors"] and not launch["observer_errors"]
    assert not (session / "stderr.log").read_bytes()
    result = {
        "status": "PASS", "scope": "LAB1-LAB4 main stages; LAB4 main selection; ABI coverage is checked by lab7_scheduler.py",
        "launch": session.name, "kernel_sha256": launch["kernel_sha256"],
        "selected_cases": 33, "records": 38, "checked_values": len(checks),
        "lab3": {"user_cases": 6, "timer_interrupts": 9, "register_probe": True, "timeout_recovery": True},
        "lab4": {"physical_cases": 4, "physical_records": 8, "sv39_main_cases": 6, "sv39_records": 6, "free_pages_after_cleanup": 40925},
        "additional": ["invalid-arguments", "ownership", "zeroed-pages", "failure-preserves-output", "csr-restoration"],
        "deferred_until_lab7": [{"case": k, "records": v} for k, v in gaps.items()],
    }
    (root / "build/lab4-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(f"PASS LAB1-LAB4 main: 33 cases, 38 records, {len(checks)} checked values")
    print("PASS LAB3 and LAB4 main checks; LAB4 ABI complete" if not gaps else "PASS LAB4 main; input ABI pending")
    print(f"Launch: {session.name}")

import json
from pathlib import Path
import re
import subprocess
import sys


root = Path(__file__).resolve().parents[1]


def check_practice(raw, summary, course):
    for x, direct, callback, arg, returned in [(7, 12, 26, 8, 24), (9, 14, 32, 10, 30)]:
        assert f"[LAB2 linking] predict x={x} direct={direct} callback={callback} calls=1" in raw
        assert (
            f"[LAB2 linking] actual x={x} direct={direct} callback={callback} "
            f"calls=1 input={arg} returned={returned}"
        ) in raw
    for round in [1, 2]:
        assert re.search(
            rf"\[LAB2 heap\] round={round} bytes=32 alignment=16 address=0x[0-9a-f]+ last=90", raw
        )
        assert f"[LAB2 heap] freed round={round} saved=90" in raw
    assert "Vec.len=4 sum=42 total=16777216 rejected=8192" in raw
    assert "regions=11 total=65536 reserved=24611 free=40925 pool=0x86023000..0x90000000" in raw
    for address, kind in [
        (0x80000000, "reserved"), (0x7ffff000, "outside"), (0x90000000, "outside"),
        (0x86022000, "reserved"), (0x86023000, "free"), (0x8FFFF000, "free"),
        (0x86023001, "unaligned"),
    ]:
        assert f"[LAB2 platform] address={address:#x} kind={kind}" in raw
    inventory = json.loads((course / "labs/support/course-resources/artifacts/link.json").read_text())["inventory"]
    entry = inventory[0]
    fixture = course / "labs/lab10-spawn/app-abi/artifacts/app-abi-c-parent.img"
    data = fixture.read_bytes()
    expected = (
        f"[LAB2 input] count={len(inventory)} enumerated={len(inventory)} "
        f"total={sum(item['bytes'] for item in inventory)} name={entry['name']} "
        f"bytes={len(data)} copied={len(data)} checksum={sum(data)} "
        "short=-1 missing=-1 preserved=true guard=true"
    )
    assert expected in raw
    assert re.search(r"\[LAB2 sbi\] version=\d+\.\d+ error=0", raw)
    for extension in ["TIME", "SRST"]:
        assert re.search(rf"\[LAB2 sbi\] extension={extension} error=0 available=[1-9]\d*", raw)
    timer = re.search(
        r"\[LAB2 sbi\] now=(\d+) deadline=(\d+) delta=10000 set=0 cancel=0 interrupts=off preserved=true", raw
    )
    assert timer and int(timer[2]) - int(timer[1]) == 10000
    for part in ["linking", "heap", "platform", "input", "sbi", "foundations"]:
        assert raw.count(f"[LAB2 {part}] PASS") == 1
    assert summary["passed"] and not summary["run_errors"]
    results = [r for r in summary["results"] if r["lab"] in [1, 2]]
    records = [r for r in summary["records"] if r["lab"] in [1, 2]]
    assert len(results) == 17 and len(records) == 18
    assert all(result["status"] == "PASS" and result["complete"] for result in results)
    for lab, cases, records in [(1, 6, 6), (2, 11, 12)]:
        assert len([r for r in summary["results"] if r["lab"] == lab]) == cases
        assert len([r for r in summary["records"] if r["lab"] == lab]) == records


if __name__ == "__main__":
    proc = subprocess.run(
        [sys.executable, "-B", "tools/judge.py", "--lab", "1", "--lab", "2", "--timeout", "90"],
        cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=110,
    )
    output = proc.stdout.decode("utf-8", errors="replace")
    (root / "build/lab2-judge.log").write_text(output)
    assert proc.returncode == 0, output[-3000:]
    paths = re.findall(r"运行记录保存在 (.+)", output)
    assert paths, "Missing launch path"
    session = Path(paths[-1].strip())
    summary = json.loads((session / "summary.json").read_text())
    raw = (session / "uart.log").read_text()
    check_practice(raw, summary, root.parents[1])
    launch = json.loads((session / "launch.json").read_text())
    assert launch["exit_code"] == 0 and launch["guest_shutdown"] and launch["stop_reason"] is None
    assert not launch["input_errors"] and not launch["observer_errors"]
    assert not (session / "stderr.log").read_bytes()
    result = {
        "status": "PASS", "launch": session.name, "kernel_sha256": launch["kernel_sha256"],
        "lab1": {"cases": 6, "records": 6}, "lab2": {"cases": 11, "records": 12},
        "practice": ["linking-7-and-9", "heap-reuse", "Box-Vec", "platform-boundaries", "input-copy", "SBI-TIME-SRST"],
    }
    (root / "build/lab2-results.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print("PASS lab2 practice checks; public LAB1 6/6, LAB2 11/11; records 18/18")
    print(f"Launch: {session.name}")

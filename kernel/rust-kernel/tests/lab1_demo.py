import json
import os
from pathlib import Path
import selectors
import subprocess
import sys
import time


root = Path(__file__).resolve().parents[1]
cases = [
    ("edit", b"R!z", b"Rustx\x08!\r", b"Line: Rust!\n"),
    ("binary-utf8", b"\x00\x80\xff", "你好Rust\n".encode(), "Line: 你好Rust\n".encode()),
    ("line-63", b"abc", b"x" * 63 + b"\n", b"Line: " + b"x" * 63 + b"\n"),
    ("line-overflow", b"xyz", b"x" * 64 + b"\n", b"Line too long (max 63 bytes)\n"),
]


def run_case(name, echo, line, expected):
    before = set((root / "build").glob("launch-*"))
    proc = subprocess.Popen(
        [sys.executable, "-B", "tools/run.py", "--timeout", "30"],
        cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
    )
    out = bytearray()
    start = time.monotonic()
    selector = selectors.DefaultSelector()
    selector.register(proc.stdout, selectors.EVENT_READ)

    def wait_for(marker, offset=0):
        while out.find(marker, offset) < 0:
            if time.monotonic() - start > 35:
                raise TimeoutError(f"{name}: timed out waiting for {marker!r}")
            if not selector.select(0.2):
                continue
            data = os.read(proc.stdout.fileno(), 65536)
            if not data:
                raise RuntimeError(f"{name}: exited before {marker!r}: {bytes(out[-600:])!r}")
            out.extend(data)
        return out.index(marker, offset) + len(marker)

    try:
        echo_start = wait_for(b"Echo: send 3 bytes\n")
        for byte in echo:  # 逐字节发送回显样本，零字节和高位为1的字节也按原值比较
            offset = len(out)
            proc.stdin.write(bytes([byte]))
            proc.stdin.flush()
            wait_for(bytes([byte]), offset)
        prompt = b"\nLine: enter text, then press Enter\n"
        line_start = wait_for(prompt)
        assert out[echo_start:line_start] == echo + prompt, f"{name}: echo bytes differ"  # 直接核对串口原始字节，屏幕上看不见的字符也不能丢
        for byte in line:
            proc.stdin.write(bytes([byte]))
            proc.stdin.flush()
            time.sleep(0.015)
        wait_for(b"UART done\n", line_start)
        rest, _ = proc.communicate(timeout=8)
        out.extend(rest)
        assert proc.returncode == 0, f"{name}: launch returned {proc.returncode}"
        sessions = set((root / "build").glob("launch-*")) - before
        assert len(sessions) == 1, f"{name}: ambiguous launch directory"
        session = sessions.pop()
        raw = (session / "uart.log").read_bytes()
        assert raw.endswith(expected + b"UART done\n"), f"{name}: unexpected line result"  # 用结尾的 UART done 定位完整一轮输出，核对退格和超长行处理
        assert "Hello,World! 来自我们的 Rust 内核\n".encode() in raw
        launch = json.loads((session / "launch.json").read_text())
        assert launch["exit_code"] == 0 and launch["stop_reason"] is None
        assert not launch["input_errors"] and not launch["observer_errors"]
        assert not (session / "stderr.log").read_bytes()
        return {
            "case": name, "status": "PASS", "launch": session.name,
            "kernel_sha256": launch["kernel_sha256"], "echo_hex": echo.hex(),
            "line_input_hex": line.hex(), "expected_tail_hex": (expected + b"UART done\n").hex(),
        }
    finally:
        selector.close()
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


if __name__ == "__main__":
    results = []
    try:
        for case in cases:
            result = run_case(*case)
            results.append(result)
            print(f"PASS {result['case']} {result['launch']}", flush=True)
    finally:
        (root / "build/lab1-demo-results.json").write_text(
            json.dumps(results, ensure_ascii=False, indent=2) + "\n"
        )

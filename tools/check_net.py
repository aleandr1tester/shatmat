# -*- coding: utf-8 -*-
"""Headless-автотест сети (P1.1): `shatmat --net-selftest`.

Хост и гость поднимаются в одном процессе (loopback, TCP 47771), без окна и
без OCR. Сценарий: подключение → ходы и хеши → обрыв → реконнект + Sync
(история и счётчики ничьих) → реванш со сменой цвета → «Ловушки» по сети
(камни/мины) и Sync посреди партии с ловушками.

Запуск: python tools/check_net.py [--exe путь\\shatmat.exe]
Код возврата 0 — все проверки прошли.
"""

import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = os.path.join(
    os.environ.get("CARGO_TARGET_DIR", os.path.expanduser("~/AppData/Local/shatmat-target")),
    "release",
    "shatmat.exe",
)


def main():
    exe = EXE
    if "--exe" in sys.argv:
        exe = sys.argv[sys.argv.index("--exe") + 1]
    if not os.path.exists(exe):
        print("нет exe: %s — сначала cargo build --release" % exe)
        return 2
    try:
        p = subprocess.run(
            [exe, "--net-selftest"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=120,
        )
    except subprocess.TimeoutExpired:
        print("ОШИБКА: --net-selftest не уложился в 120 с")
        return 1
    out = ((p.stdout or "") + (p.stderr or "")).strip()
    print(out)
    ok = p.returncode == 0 and "net-selftest: OK" in out
    print("итого: сетевой автотест — %s" % ("OK" if ok else "ОШИБКА"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())

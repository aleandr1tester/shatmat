"""Тяжёлый UI-тест: кнопки, текст, языки. Запускать ПЕРЕД публикацией.

3 режима × 6 языков × 8 экранов = 144 запуска игры в скриншот-режиме с
SHATMAT_AUDIT_DIR: ловит наложения кнопок друг на друга и текст, который не
влезает даже минимальным кеглем. Если найден хотя бы один случай — падает с
ненулевым кодом, и релиз не начинается.

В будни (правки в игре) его не гоняют: это долго. Его вызывает
`tools/release.ps1` перед `gh release create`.

Запуск: python tools/test_ui.py [--verbose]
"""

import io
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = os.path.join(
    os.environ.get("CARGO_TARGET_DIR", os.path.expanduser("~/AppData/Local/shatmat-target")),
    "release",
    "shatmat.exe",
)

MODES = ["hybrid", "chess", "checkers"]
LANGS = ["ru", "en", "de", "es", "fr", "tr"]
DEMOS = [
    "settings",
    "board",
    "net",
    "guide",
    "guide_chess",
    "guide_checkers",
    "journal",
    "review",
]


def run_audit(out_dir, demo, lang, mode):
    shot = os.path.join(out_dir, "shot_%s_%s_%s.png" % (mode, lang, demo))
    env = dict(os.environ)
    env["SHATMAT_AUDIT_DIR"] = out_dir
    subprocess.run(
        [EXE, "--screenshot", shot, "--demo", demo, "--lang", lang, "--mode", mode],
        check=False,
        env=env,
        timeout=30,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    stem = os.path.splitext(os.path.basename(shot))[0]
    report = os.path.join(out_dir, "audit-%s.txt" % stem)
    if os.path.exists(shot):
        os.remove(shot)
    if not os.path.exists(report):
        return ["не создан отчёт аудита"]
    body = io.open(report, "r", encoding="utf-8", errors="replace").read().strip()
    os.remove(report)
    if not body:
        return []
    lines = [l for l in body.split("\n") if l.strip()]
    return lines


def main():
    verbose = "--verbose" in sys.argv
    if not os.path.exists(EXE):
        raise SystemExit("нет exe: сначала cargo build --release")
    out_dir = os.path.join(tempfile.gettempdir(), "shatmat_audit")
    os.makedirs(out_dir, exist_ok=True)
    bad = 0
    for mode in MODES:
        for lang in LANGS:
            for demo in DEMOS:
                problems = run_audit(out_dir, demo, lang, mode)
                for p in problems:
                    bad += 1
                    print("[%s/%s/%s] %s" % (mode, lang, demo, p))
                if verbose:
                    print("ok: %s/%s/%s" % (mode, lang, demo))
    print("итого проблем раскладки: %d (прогонов %d)" % (bad, len(MODES) * len(LANGS) * len(DEMOS)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

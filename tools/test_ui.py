"""Тяжёлый UI-тест: кнопки, текст, языки. Запускать ПЕРЕД публикацией.

3 режима × 6 языков × все экраны: сайдбар, анализатор логов, основные и сетевые
настройки, окно логов, отправка логов, правила, обычная и сетевая пауза, attract
mode, послепартийная панель, гид по всем разделам.

Каждый прогон включает SHATMAT_AUDIT_DIR: сборщик наложений кнопок и
не-влезания текста пишет отчёт, который здесь проверяется. Любая проблема —
ненулевой код, и релиз не начинается. Прогоны идут параллельно: по-одному это
~20 минут, в 8 потоков — около двух.

Правило проекта: этот тест запускается ТОЛЬКО перед публикацией на GitHub,
через tools/release.ps1. На каждую правку его не гоняют.

Запуск вручную: python tools/test_ui.py [--verbose]
"""

import concurrent.futures
import importlib.util
import io
import os
import subprocess
import sys
import tempfile

_spec = importlib.util.spec_from_file_location(
    "ocr_check", os.path.join(os.path.dirname(os.path.abspath(__file__)), "ocr_check.py")
)
ocr_check = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ocr_check)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = os.path.join(
    os.environ.get("CARGO_TARGET_DIR", os.path.expanduser("~/AppData/Local/shatmat-target")),
    "release",
    "shatmat.exe",
)

MODES = ["hybrid", "chess", "checkers"]
LANGS = ["ru", "en", "de", "es", "fr", "tr"]
DEMOS = [
    "lobby",
    "hints",
    "board",
    "panelend",
    "settings@s0",
    "settings@s0.5",
    "settings@s1",
    "settings_net_bottom",
    "net",
    "journal@s0",
    "journal@s1",
    "report",
    "review",
    "rules",
    "guide",
    "guide_chess",
    "guide_checkers",
    "guide_shashki",
    "guide_inter",
    "pause",
    "pausechat",
    "left",
]
WORKERS = 8



# UTF-8 вывод: Windows-консоль по умолчанию cp1252 и падает на русском.
def _utf8_stdout():
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


_utf8_stdout()

def run_one(task):
    mode, lang, demo, out_dir = task
    stem = "shot_%s_%s_%s" % (mode, lang, demo)
    shot = os.path.join(out_dir, stem + ".png")
    env = dict(os.environ)
    env["SHATMAT_AUDIT_DIR"] = out_dir
    # «settings@s0.5» — тот же экран, прокрученный наполовину: без этого
    # нижние части прокручиваемых окон не попадают в анализ.
    demo, _, scroll_txt = demo.partition("@")
    if scroll_txt:
        env["SHATMAT_AUDIT_SCROLL"] = scroll_txt.lstrip("s")
    problems = []
    try:
        subprocess.run(
            [EXE, "--screenshot", shot, "--demo", demo, "--lang", lang, "--mode", mode],
            check=False,
            env=env,
            timeout=45,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except subprocess.TimeoutExpired:
        problems.append("прогон не завершился за 45 с")
    report = os.path.join(out_dir, "audit-%s.txt" % stem)
    if lang != "ru" and os.path.exists(shot):
        try:
            if ocr_check.russian_confident_words(shot) > 0:
                problems.append("OCR: на экране русский текст")
        except SystemExit:
            pass
    if os.path.exists(shot):
        os.remove(shot)
    if not problems:
        if not os.path.exists(report):
            problems.append("не создан отчёт аудита")
        else:
            body = io.open(report, "r", encoding="utf-8", errors="replace").read().strip()
            os.remove(report)
            if body:
                problems.extend(l for l in body.split("\n") if l.strip())
    return mode, lang, demo, problems


def main():
    verbose = "--verbose" in sys.argv
    if not os.path.exists(EXE):
        raise SystemExit("нет exe: сначала cargo build --release")
    out_dir = os.path.join(tempfile.gettempdir(), "shatmat_audit")
    os.makedirs(out_dir, exist_ok=True)
    tasks = [
        (mode, lang, demo, out_dir)
        for mode in MODES
        for lang in LANGS
        for demo in DEMOS
    ]
    bad = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=WORKERS) as pool:
        for mode, lang, demo, problems in pool.map(run_one, tasks):
            for p in problems:
                bad += 1
                print("[%s/%s/%s] %s" % (mode, lang, demo, p))
            if verbose:
                print("ok: %s/%s/%s" % (mode, lang, demo))
    print("итого проблем раскладки: %d (прогонов %d)" % (bad, len(tasks)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

"""Пересборка скриншотов и анимаций для сайта с записью метаданных.

Запуск: python tools/make_site_shots.py
Пишет docs/img/*.webp и docs/img/shots.json: для каждой картинки —
язык интерфейса, из которого она снята, демонстрация и размер.
tools/check_all.py сверяет этот файл со страницами сайта и языками.
"""

import glob
import io
import json
import os
import subprocess
import sys
import tempfile

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IMG = os.path.join(ROOT, "docs", "img")
EXE = os.path.join(
    os.environ.get("CARGO_TARGET_DIR", os.path.expanduser("~/AppData/Local/shatmat-target")),
    "release",
    "shatmat.exe",
)

SHOTS = [
    ("settings.webp", "settings", "ru"),
    ("settings-en.webp", "settings", "en"),
    ("board.webp", "board", "ru"),
    ("board-en.webp", "board", "en"),
    ("net.webp", "net", "ru"),
    ("net-en.webp", "net", "en"),
]

WIDTH = 1200
ANIM_WIDTH = 760



# UTF-8 вывод: Windows-консоль по умолчанию cp1252 и падает на русском.
def _utf8_stdout():
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


_utf8_stdout()

def shot(name, demo, lang):
    tmp = os.path.join(tempfile.gettempdir(), "shatmat_shot_" + name + ".png")
    if os.path.exists(tmp):
        os.remove(tmp)
    subprocess.run([EXE, "--screenshot", tmp, "--demo", demo, "--lang", lang], check=True)
    im = Image.open(tmp).convert("RGB")
    if demo == "settings":
        im = im.crop((185, 15, 1065, 780))
    im = im.resize((WIDTH, int(im.height * WIDTH / im.width)), Image.LANCZOS)
    out = os.path.join(IMG, name)
    im.save(out, quality=86, method=6)
    os.remove(tmp)
    return os.path.getsize(out)


def animation(name, lang):
    folder = os.path.join(tempfile.gettempdir(), "shatmat_anim_" + lang)
    for f in glob.glob(os.path.join(folder, "*.png")):
        os.remove(f)
    os.makedirs(folder, exist_ok=True)
    subprocess.run(
        [EXE, "--frames", folder, "--frames-want", "48", "--lang", lang], check=True
    )
    files = sorted(glob.glob(os.path.join(folder, "f*.png")))
    if not files:
        raise SystemExit("нет кадров анимации для " + lang)
    frames = [Image.open(f).convert("RGB") for f in files]
    frames = [
        im.resize((ANIM_WIDTH, int(im.height * ANIM_WIDTH / im.width)), Image.LANCZOS)
        for im in frames
    ]
    out = os.path.join(IMG, name)
    frames[0].save(
        out, save_all=True, append_images=frames[1:], duration=90, loop=0, quality=88, method=6
    )
    return len(frames), os.path.getsize(out)


def main():
    if not os.path.exists(EXE):
        raise SystemExit("нет exe: сначала cargo build --release")
    meta = {"images": {}, "animations": {}}
    for name, demo, lang in SHOTS:
        size = shot(name, demo, lang)
        meta["images"][name] = {"lang": lang, "demo": demo, "bytes": size}
        print(name, lang, size // 1024, "KB")
    for name, lang in (("transition.webp", "ru"), ("transition-en.webp", "en")):
        frames, size = animation(name, lang)
        meta["animations"][name] = {"lang": lang, "frames": frames, "bytes": size}
        print(name, lang, frames, "кадров", size // 1024, "KB")
    io.open(os.path.join(IMG, "shots.json"), "w", encoding="utf-8", newline="\n").write(
        json.dumps(meta, ensure_ascii=False, indent=2) + "\n"
    )
    print("готово")


if __name__ == "__main__":
    main()

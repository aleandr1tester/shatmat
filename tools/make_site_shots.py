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
SETTINGS = os.path.join(os.path.dirname(EXE), "settings.cfg")
EXE_MUSIC = os.path.join(os.path.dirname(EXE), "music")

SHOTS = [
    ("settings.webp", "settings", "ru"),
    ("settings-en.webp", "settings", "en"),
    ("board.webp", "board", "ru"),
    ("board-en.webp", "board", "en"),
    ("net.webp", "net", "ru"),
    ("net-en.webp", "net", "en"),
    ("traps.webp", "traps", "ru"),
    ("traps-en.webp", "traps", "en"),
    ("traps-hidden.webp", "traps_hidden", "ru"),
    ("traps-hidden-en.webp", "traps_hidden", "en"),
]

WIDTH = 1200
ANIM_WIDTH = 760



# UTF-8 вывод: Windows-консоль по умолчанию cp1252 и падает на русском.
def _utf8_stdout():
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


_utf8_stdout()


def shot_env():
    """Окружение для съёмки: заводские настройки.

    Снимаем в нативном масштабе экрана: на дисплее 125–150 % шрифты
    растеризуются сразу крупнее и чётче, а при уменьшении до ширины сайта
    картинка остаётся резкой. Раскладка в логических пикселях одинакова на
    любой машине, поэтому кроп настроек пересчитывается на масштаб снимка
    (`shot()`), а не задан в физических пикселях. Принудительный 100 %
    (`__COMPAT_LAYER=DPIUNAWARE`) давал мягкий текст: кроп настроек 880 px
    потом растягивался до 1200.
    """
    return os.environ.copy()


def shot(name, demo, lang):
    tmp = os.path.join(tempfile.gettempdir(), "shatmat_shot_" + name + ".png")
    if os.path.exists(tmp):
        os.remove(tmp)
    subprocess.run(
        [EXE, "--screenshot", tmp, "--demo", demo, "--lang", lang],
        check=True,
        env=shot_env(),
    )
    im = Image.open(tmp).convert("RGB")
    # Масштаб экрана: окно в логических пикселях всегда 1240 px в ширину
    # (на экранах уже 1300 px оно чуть уже — тогда кроп просто немного
    # сдвинется, на глаз незаметно).
    scale = im.width / 1240.0
    if demo == "settings":
        # Кроп настроек: окно по центру, его ширина 762 логических px.
        # Нижняя граница — по высоте кадра: окно подгоняется под экран, и на
        # маленьком экране кадр ниже 780 логических px.
        box = (185, 15, 1065, min(780, im.height / scale))
        im = im.crop(
            tuple(int(round(v * scale)) for v in box)
        )
    # Уменьшаем до ширины сайта, но никогда не растягиваем: апскейл делал
    # мелкий текст мутным, а на сайте картинка всё равно масштабируется по
    # ширине колонки.
    if im.width > WIDTH:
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
        [EXE, "--frames", folder, "--frames-want", "48", "--lang", lang],
        check=True,
        env=shot_env(),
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
    # Снимки снимаются с заводскими настройками: чужой settings.cfg рядом с
    # exe (от ручных запусков) менял бы режим, громкости и состав правил на
    # картинках сайта. Прячем файл на время съёмки и возвращаем как был.
    saved_settings = None
    if os.path.exists(SETTINGS):
        with open(SETTINGS, "rb") as f:
            saved_settings = f.read()
        os.remove(SETTINGS)
    # Музыка ищется сначала рядом с exe, потом в рабочей папке (корень репо).
    # Старая папка music рядом с exe давала бы в снимках чужой плейлист —
    # убираем её на время съёмки, чтобы игра взяла треки из репозитория.
    music_backup = EXE_MUSIC + ".shots-bak"
    moved_music = False
    if os.path.isdir(EXE_MUSIC):
        if os.path.isdir(music_backup):
            import shutil
            shutil.rmtree(music_backup)
        os.rename(EXE_MUSIC, music_backup)
        moved_music = True
    meta = {"images": {}, "animations": {}}
    try:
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
    finally:
        # exe мог создать свой settings.cfg при съёмке — убираем его и
        # возвращаем прежний, если он был.
        if os.path.exists(SETTINGS):
            os.remove(SETTINGS)
        if saved_settings is not None:
            with open(SETTINGS, "wb") as f:
                f.write(saved_settings)
        if moved_music:
            if os.path.isdir(EXE_MUSIC):
                import shutil
                shutil.rmtree(EXE_MUSIC)
            os.rename(music_backup, EXE_MUSIC)


if __name__ == "__main__":
    main()

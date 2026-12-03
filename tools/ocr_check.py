"""OCR-проверка скриншотов: ищет русский текст там, где язык не русский.

Идея: Tesseract с русской моделью на латинском интерфейсе выдаёт мусор, но
уверенность распознавания низкая. Настоящие русские строки дают много
уверенных кириллических слов. Поэтому считаем слова из одних кириллических
букв (3+) с confidence >= 75 и ругаемся, если их 5 и больше.

Запуск: python tools/ocr_check.py <папка-или-файл> [--lang en]
       python tools/ocr_check.py docs/img   (по именам файлов *-en.webp)
"""

import io
import os
import re
import shutil
import subprocess
import sys
import tempfile

TESS_DEFAULT = r"C:\Program Files\Tesseract-OCR\tesseract.exe"
CONF_MIN = 75.0
WORDS_MIN = 1


def _tess() -> str:
    exe = os.environ.get("TESSERACT", TESS_DEFAULT)
    if not os.path.exists(exe):
        raise SystemExit("Tesseract не найден: " + exe)
    return exe


def _tessdata() -> str:
    """Локальная копия tessdata с русской моделью и конфигами.

    В Program Files писать нельзя, поэтому один раз готовим папку в
    %LOCALAPPDATA%\\shatmat\\tessdata: копируем configs и eng, скачиваем rus.
    """
    pref = os.environ.get("TESSDATA_PREFIX")
    if pref and os.path.isdir(pref) and os.path.exists(os.path.join(pref, "rus.traineddata")):
        return pref
    base = os.path.join(os.environ.get("LOCALAPPDATA", tempfile.gettempdir()), "shatmat", "tessdata")
    os.makedirs(base, exist_ok=True)
    src = os.path.dirname(_tess())
    for name in ("configs", "tessconfigs"):
        s = os.path.join(src, "tessdata", name)
        d = os.path.join(base, name)
        if os.path.isdir(s) and not os.path.isdir(d):
            shutil.copytree(s, d)
    for name in ("eng.traineddata", "osd.traineddata"):
        s = os.path.join(src, "tessdata", name)
        d = os.path.join(base, name)
        if os.path.exists(s) and not os.path.exists(d):
            shutil.copy2(s, d)
    rus = os.path.join(base, "rus.traineddata")
    if not os.path.exists(rus):
        import urllib.request
        url = "https://github.com/tesseract-ocr/tessdata_fast/raw/main/rus.traineddata"
        urllib.request.urlretrieve(url, rus)
    return base


def _mean_conf(image_path: str, lang: str) -> float:
    """Средняя уверенность Tesseract по словам длиной 4+ для одного языка."""
    exe = _tess()
    env = dict(os.environ)
    env["TESSDATA_PREFIX"] = _tessdata()
    stem = os.path.join(
        tempfile.gettempdir(),
        "shatmat_ocr_%s_%s" % (lang, abs(hash(image_path)) % 10**8),
    )
    try:
        subprocess.run(
            [exe, image_path, stem, "-l", lang, "--psm", "6", "tsv"],
            check=False, env=env, timeout=60,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        tsv = stem + ".tsv"
        if not os.path.exists(tsv):
            return 0.0
        text = io.open(tsv, "r", encoding="utf-8", errors="replace").read()
    finally:
        for f in (stem + ".tsv",):
            if os.path.exists(f):
                os.remove(f)
    total, n = 0.0, 0
    for line in text.split("\n")[1:]:
        cols = line.split("\t")
        if len(cols) < 12:
            continue
        if len(cols[11].strip()) < 4:
            continue
        try:
            total += float(cols[10])
            n += 1
        except ValueError:
            pass
    return total / n if n else 0.0


def russian_confident_words(image_path: str) -> int:
    """0 — латинский интерфейс; >0 — похоже на русский текст.

    Сравниваем среднюю уверенность: русская модель распознаёт русский текст
    заметно увереннее английской. Латинский интерфейс, прочитанный русской
    моделью, даёт низкую уверенность и высокую у английской.
    """
    eng = _mean_conf(image_path, "eng")
    rus = _mean_conf(image_path, "rus")
    if rus >= 40.0 and rus > eng + 10.0:
        return int(round(rus - eng))
    return 0


def main():
    if len(sys.argv) < 2:
        raise SystemExit("укажите папку или файл со скриншотами")
    root = sys.argv[1]
    files = []
    if os.path.isdir(root):
        for name in sorted(os.listdir(root)):
            if name.endswith((".png", ".webp")) and "-ru" not in name and not name.endswith("transition.webp"):
                files.append(os.path.join(root, name))
    else:
        files.append(root)
    bad = 0
    for f in files:
        n = russian_confident_words(f)
        if n >= WORDS_MIN:
            bad += 1
            print("русский текст: %s (%d слов)" % (os.path.basename(f), n))
        else:
            print("ok: %s (%d)" % (os.path.basename(f), n))
    print("итого подозрительных: %d из %d" % (bad, len(files)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

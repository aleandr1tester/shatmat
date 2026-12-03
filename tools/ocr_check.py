"""OCR-проверка скриншотов: ищет русский текст там, где язык не русский.

Две защиты от ложных срабатываний:

1. «Различимые» кириллические буквы. OCR не знает кодировки и читает латиницу
   кириллицей: a→а, e→е, o→о, p→р, c→с, x→х, y→у. Поэтому а, е, о в счёт не
   идут. Настоящий русский почти всегда содержит ы, э, я, ю, и, ё — их и
   ищем в словах длиной 3+ с уверенностью >= 75.
2. Сравнение уверенности моделей: русская модель должна быть увереннее
   английской на том же кадре (латиница, прочитанная русской моделью, даёт
   низкую уверенность).

Запуск: python tools/ocr_check.py <папка-или-файл>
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


# Буквы, которые есть только в кириллице (а, е, о не в счёт: они совпадают
# с латинскими a, e, o и OCR их путает). По ним отличаем русский текст от
# «кириллического мусора», которым русская модель читает латиницу.
DISTINCT_CYR = "ыэяюиё"


def distinctive_russian_words(image_path: str) -> int:
    """Слова с «различимыми» кириллическими буквами — признак настоящего русского."""
    exe = _tess()
    env = dict(os.environ)
    env["TESSDATA_PREFIX"] = _tessdata()
    stem = os.path.join(tempfile.gettempdir(), "shatmat_ocr_d" + str(abs(hash(image_path)) % 10**8))
    try:
        subprocess.run(
            [exe, image_path, stem, "-l", "rus", "--psm", "6", "tsv"],
            check=False, env=env, timeout=60,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        tsv = stem + ".tsv"
        if not os.path.exists(tsv):
            return 0
        text = io.open(tsv, "r", encoding="utf-8", errors="replace").read()
    finally:
        for f in (stem + ".tsv",):
            if os.path.exists(f):
                os.remove(f)
    n = 0
    for line in text.split("\n")[1:]:
        cols = line.split("\t")
        if len(cols) < 12:
            continue
        word = cols[11].strip()
        if not re.fullmatch(r"[а-яёА-ЯЁ]{3,}", word):
            continue
        if not any(ch in DISTINCT_CYR for ch in word.lower()):
            continue
        try:
            if float(cols[10]) >= CONF_MIN:
                n += 1
        except ValueError:
            pass
    return n


def russian_confident_words(image_path: str) -> int:
    """0 — латинский интерфейс; >0 — похоже на русский текст.

    Сравниваем среднюю уверенность: русская модель распознаёт русский текст
    заметно увереннее английской. Латинский интерфейс, прочитанный русской
    моделью, даёт низкую уверенность и высокую у английской.
    """
    eng = _mean_conf(image_path, "eng")
    rus = _mean_conf(image_path, "rus")
    distinct = distinctive_russian_words(image_path)
    # Настоящий русский: есть различимые буквы (ы, э, я, ю, и, ё) и русская
    # модель уверена. Одного перевеса уверенности мало — она путает латиницу.
    if distinct >= 3 and rus >= 40.0 and rus > eng:
        return distinct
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

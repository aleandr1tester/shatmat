"""Проверки перед релизом, поверх build.rs.

Запуск: python tools/check_all.py
Что проверяется:
  - словари: покрытие, пустые строки, подстановки, русский текст (check_i18n);
  - README, README.en, GLOSSARY, CODE_MAP: есть и говорят о трёх режимах;
  - MODESHIFT: в не-русских переводах режим называется ModeShift, в русском — Сумерки;
  - модальные окна: у логов и гида есть перехват кликов (shield);
  - сайт: страница ru берёт русские картинки, en — английские;
  - метаданные картинок (docs/img/shots.json): язык съёмки совпадает с языком
    страницы, файлы свежее словарей (после правок перевода скриншоты надо переснять);
  - анимации: кадров не меньше 40 и язык кадров совпадает с языком страницы.

Кнопки, текст и языки интерфейса проверяет отдельный тяжёлый тест
`tools/test_ui.py` — он запускается перед публикацией, а не на каждую правку.
"""

import io
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LANGS = ["en", "de", "es", "fr", "tr", "ru"]
errors = []
warnings = []



# UTF-8 вывод: Windows-консоль по умолчанию cp1252 и падает на русском.
def _utf8_stdout():
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


_utf8_stdout()

def read(rel):
    return io.open(os.path.join(ROOT, rel), "r", encoding="utf-8", newline="").read().replace(
        "\r\n", "\n"
    )


def check_dicts():
    sys.path.insert(0, os.path.join(ROOT, "tools"))
    import check_i18n  # noqa: F401  (скрипт сам печатает отчёт)

    ids = [l.strip() for l in read("lang/msgids.txt").split("\n") if l.strip()]
    if not ids:
        errors.append("msgids.txt пуст")
    # ru — исходный язык (msgid = перевод), считаем только переводные каталоги.
    for lang in [l for l in LANGS if l != "ru"]:
        po = read("lang/%s.po" % lang)
        pairs = re.findall(r'msgid "(.*)"\nmsgstr "(.*)"', po)
        table = dict(pairs)
        if len(table) != len(ids):
            warnings.append("%s: переводов %d, строк %d" % (lang, len(table), len(ids)))
        if lang != "ru":
            for key, val in table.items():
                if re.search("[А-Яа-яЁё]", val):
                    errors.append("%s: русский текст в «%s»" % (lang, val))
    # ModeShift: режим называется так во всех языках, кроме русского
    for lang in ["en", "de", "es", "fr", "tr"]:
        table = dict(re.findall(r'msgid "(.*)"\nmsgstr "(.*)"', read("lang/%s.po" % lang)))
        for key in ("Сумерки", "СУМЕРКИ"):
            val = table.get(key)
            if val is not None and "modeshift" not in val.lower():
                errors.append("%s: режим должен называться ModeShift, а не «%s»" % (lang, val))
    ru = dict(re.findall(r'msgid "(.*)"\nmsgstr "(.*)"', read("lang/ru.po")))
    if "Сумерки" in ru and "Сумерки" not in ru["Сумерки"]:
        errors.append("ru: режим должен остаться «Сумерки»")


def check_docs():
    for f in ("README.md", "README.en.md", "docs/GLOSSARY.md", "docs/CODE_MAP.md"):
        if not os.path.exists(os.path.join(ROOT, f)):
            errors.append("нет документа " + f)
    ru = read("README.md")
    en = read("README.en.md")
    for s in ("Сумерки", "Упрощённые шахматы XV века", "Русские шашки 8×8", "Код правил"):
        if s not in ru:
            errors.append("README.md: нет «%s»" % s)
    for s in ("ModeShift", "Simplified 15th-century chess", "Russian checkers 8×8", "Rules code"):
        if s not in en:
            errors.append("README.en.md: нет «%s»" % s)
    if "ModeShift" not in read("docs/GLOSSARY.md"):
        errors.append("GLOSSARY: нет ModeShift")
    if "Nature" not in read("docs/CODE_MAP.md"):
        errors.append("CODE_MAP: нет Nature")


def check_modals():
    src = read("src/main.rs")
    for needle in ("logs_shield", "guide_shield"):
        if needle not in src:
            errors.append("нет защиты модального окна: " + needle)
    if "modal" not in src:
        errors.append("нет признака modal (клики под окнами)")


def check_site():
    mapping = {
        "docs/ru/index.html": "transition.webp",
        "docs/index.html": "transition-en.webp",
    }
    for page, anim in mapping.items():
        html = read(page)
        lang = "ru" if "/ru/" in page else "en"
        if anim not in html:
            errors.append("%s: не подключена анимация %s" % (page, anim))
        other = "transition-en.webp" if lang == "ru" else "transition.webp"
        if other in html:
            errors.append("%s: чужая анимация %s" % (page, other))
        for chunk in html.split("img/")[1:]:
            name = re.match(r"[A-Za-z0-9_.-]+", chunk)
            if not name:
                continue
            name = name.group(0)
            if not name.endswith(".webp"):
                continue
            p = os.path.join(ROOT, "docs", "img", name)
            if not os.path.exists(p):
                errors.append("%s: нет файла img/%s" % (page, name))
            elif os.path.getsize(p) > 1_500_000:
                errors.append("img/%s: слишком тяжёлый" % name)
            wrong = (lang == "ru" and name.endswith("-en.webp")) or (
                lang == "en" and not name.endswith("-en.webp")
            )
            if wrong:
                errors.append("%s: картинка %s не на языке страницы" % (page, name))
    # метаданные съёмки
    meta_path = os.path.join(ROOT, "docs", "img", "shots.json")
    if not os.path.exists(meta_path):
        warnings.append("нет docs/img/shots.json — переснимите скриншоты make_site_shots.py")
        return
    meta = json.load(io.open(meta_path, "r", encoding="utf-8"))
    newest = max(
        os.path.getmtime(os.path.join(ROOT, "lang", l + ".po")) for l in LANGS
    )
    for group in ("images", "animations"):
        for name, info in meta.get(group, {}).items():
            p = os.path.join(ROOT, "docs", "img", name)
            if not os.path.exists(p):
                errors.append("shots.json: нет файла " + name)
                continue
            if os.path.getmtime(p) + 1.0 < newest:
                errors.append("%s: снят раньше правок словаря — переснимите" % name)
            if group == "animations" and info.get("frames", 0) < 40:
                errors.append("%s: кадров %d, мало" % (name, info.get("frames", 0)))
            need = "en" if name.endswith("-en.webp") else "ru"
            if info.get("lang") != need:
                errors.append("%s: снят на языке %s, а нужен %s" % (name, info.get("lang"), need))


def check_net():
    """Headless-автотест сети (P1.1): `shatmat --net-selftest` через check_net.py.

    Без окна и OCR, ~5 с; нужен собранный exe (release). Если exe нет —
    предупреждение, а не ошибка (check_all гоняют и по исходникам).
    """
    exe = os.path.join(
        os.environ.get("CARGO_TARGET_DIR", os.path.expanduser("~/AppData/Local/shatmat-target")),
        "release",
        "shatmat.exe",
    )
    if not os.path.exists(exe):
        warnings.append("сетевой автотест пропущен: нет exe (%s)" % exe)
        return
    try:
        r = subprocess.run(
            [sys.executable, os.path.join(ROOT, "tools", "check_net.py")],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=180,
        )
    except subprocess.TimeoutExpired:
        errors.append("сетевой автотест: не уложился в 180 с")
        return
    if r.returncode != 0:
        tail = (r.stdout or r.stderr or "").strip().splitlines()
        errors.append("сетевой автотест: " + (tail[-1] if tail else "ошибка"))


def check_web_sync():
    """Веб-сборка не должна быть старше ядра (правила игры и ИИ).

    `src/game.rs` (правила), `src/ai.rs` (ИИ) и `src/rulecode.rs` — общий код
    desktop и web. Если ядро поменяли, а wasm не пересобрали — web играет по
    старым правилам/ИИ. Остальные расхождения web ↔ desktop (звук, настройки,
    паки, сеть, вёрстка) перечислены в docs/web/README.md — о них сообщаем
    отдельно до релиза.
    """
    wasm = os.path.join(ROOT, "docs", "web", "pkg", "shatmat_bg.wasm")
    if not os.path.exists(wasm):
        warnings.append("нет web-сборки docs/web/pkg/shatmat_bg.wasm — соберите tools/build_web.ps1")
        return
    wasm_t = os.path.getmtime(wasm)
    core = ["src/game.rs", "src/ai.rs", "src/rulecode.rs"]
    stale = [f for f in core if os.path.getmtime(os.path.join(ROOT, f)) > wasm_t]
    if stale:
        errors.append(
            "web-сборка старше ядра (%s) — пересоберите tools/build_web.ps1 и проверьте web"
            % ", ".join(stale)
        )
    # DOM-версия (docs/web/v2): своё лёгкое ядро web_core, но те же правила/ИИ/код
    # правил/i18n/лог — оно тоже не должно отставать от исходников.
    wasm2 = os.path.join(ROOT, "docs", "web", "v2", "pkg", "core_bg.wasm")
    if os.path.exists(wasm2):
        wasm2_t = os.path.getmtime(wasm2)
        core2 = [
            "src/game.rs", "src/ai.rs", "src/rulecode.rs", "src/i18n.rs",
            "src/logging.rs", "src/bin/web_core.rs",
        ]
        stale2 = [
            f for f in core2
            if os.path.exists(os.path.join(ROOT, f))
            and os.path.getmtime(os.path.join(ROOT, f)) > wasm2_t
        ]
        if stale2:
            errors.append(
                "DOM-ядро web (v2) старше исходников (%s) — пересоберите tools/build_web.ps1"
                % ", ".join(stale2)
            )


def main():
    # Тяжёлый UI-тест (кнопки/текст/языки) вынесен в tools/test_ui.py:
    # он долгий и запускается только перед публикацией (tools/release.ps1).
    check_dicts()
    check_docs()
    check_modals()
    check_site()
    check_web_sync()
    check_net()
    for w in warnings:
        print("предупреждение: " + w)
    for e in errors:
        print("ОШИБКА: " + e)
    print("итого: ошибок %d, предупреждений %d" % (len(errors), len(warnings)))
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())

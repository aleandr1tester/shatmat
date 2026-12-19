"""Отчёт «Ловушки и ИИ» по CSV и картам арены (0.26.2).

Читает результаты `shatmat --arena` с включёнными «Ловушками»
(`SHATMAT_ARENA_TRAPS=1`, при скрытых — ещё `SHATMAT_ARENA_TRAPS_HIDDEN=1`,
карты — `SHATMAT_ARENA_TRAPS_MAP=<file>`):

  * CSV с колонками `stones_w`, `stones_b`, `caught_w`, `caught_b`,
    `stepped_w`, `stepped_b`, `closed_w`, `closed_b`, `mines_end_w`,
    `mines_end_b` (и обычными `plies`, `winner`, ...);
  * файл карты: строки `game,<seed>,<pair>`, `stone,<side>,<vertex>,<count>`,
    `mine,<side>,<cell>,<count>`, `closed,<side>,<cell>,<count>`,
    `threat,<side>,<cell>,<count>`.

Скрипт печатает сводку по наборам (сколько камней ставит ИИ, сколько фигур
ловит минами, сколько раз шашка сама вошла на мину) и тепловые карты:
куда ставят камни (пересечения 7×7) и на какие клетки нацелены мины
(`closed` — сработали, `threat` — создана угроза).

Запуск:
  python tools/trap_report.py <каталог>            # печать в stdout
  python tools/trap_report.py <каталог> --md out.md
"""

import csv
import glob
import io
import os
import sys


def _utf8_stdout():
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


_utf8_stdout()


def read_rows(path):
    with io.open(path, "r", encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f))


def avg(rows, key):
    if not rows:
        return 0.0
    return sum(float(r.get(key) or 0) for r in rows) / len(rows)


def read_map(path):
    """Вернуть словарь: (kind, side, idx) -> count."""
    out = {}
    if not os.path.exists(path):
        return out
    for line in io.open(path, "r", encoding="utf-8"):
        t = line.strip().split(",")
        if len(t) != 4:
            continue
        kind, side, idx, cnt = t[0], int(t[1]), int(t[2]), int(t[3])
        out[(kind, side, idx)] = out.get((kind, side, idx), 0) + cnt
    return out


def fmt(x):
    return ("%.2f" % x).replace(".", ",")


def grid_7(hist, side):
    """Тепловая карта пересечений 7×7: ряд j — от 7 (верх) к 1."""
    lines = []
    for j in range(7, 0, -1):
        row = []
        for i in range(1, 8):
            v = (j - 1) * 7 + (i - 1)
            row.append("%2d" % hist.get(("stone", side, v), 0))
        lines.append("  j=%d  %s" % (j, " ".join(row)))
    lines.append("        i= 1  2  3  4  5  6  7")
    return "\n".join(lines)


def grid_8(hist, kind, side):
    """Клетки 8×8: показываем внутренние 6×6 (b..g × 2..7) — там бывают мины."""
    lines = []
    for r in range(6, 0, -1):
        row = []
        for f in range(1, 7):
            row.append("%3d" % hist.get((kind, side, r * 8 + f), 0))
        lines.append("  %d  %s" % (r + 1, " ".join(row)))
    lines.append("     b   c   d   e   f   g")
    return "\n".join(lines)


def top_cells(hist, kind, side, n=8):
    """Топ клеток в шахматной записи: (буква файла, номер ряда)."""
    xs = [(chr(97 + (k[2] % 8)) + str(k[2] // 8 + 1), v)
          for k, v in hist.items() if k[0] == kind and k[1] == side]
    xs.sort(key=lambda t: (-t[1], t[0]))
    return xs[:n]


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if not args:
        raise SystemExit(__doc__)
    root = args[0]
    md_out = None
    if "--md" in sys.argv:
        md_out = sys.argv[sys.argv.index("--md") + 1]

    out = []

    def p(s=""):
        out.append(s)
        print(s)

    csvs = sorted(glob.glob(os.path.join(root, "*.csv")))
    rows_by = {}
    for f in csvs:
        name = os.path.basename(f)[:-4]
        rows = read_rows(f)
        if not rows or "stones_w" not in rows[0]:
            continue
        rows_by[name] = rows

    p("## Сводка по наборам (ловушки включены)")
    p()
    p("| набор | партий | ср. ходов | камней/партию (бел/чёрн) | поймано (бел/чёрн) | шашка сама на мину (бел/чёрн) | мин в конце |")
    p("|---|---:|---:|---:|---:|---:|---:|")
    for name in sorted(rows_by):
        rows = rows_by[name]
        p("| %s | %d | %s | %s / %s | %s / %s | %s / %s | %s / %s |" % (
            name, len(rows), fmt(avg(rows, "plies")),
            fmt(avg(rows, "stones_w")), fmt(avg(rows, "stones_b")),
            fmt(avg(rows, "caught_w")), fmt(avg(rows, "caught_b")),
            fmt(avg(rows, "stepped_w")), fmt(avg(rows, "stepped_b")),
            fmt(avg(rows, "mines_end_w")), fmt(avg(rows, "mines_end_b")),
        ))
    p()

    maps = sorted(glob.glob(os.path.join(root, "map2-*.txt"))) + \
        sorted(glob.glob(os.path.join(root, "map-*.txt")))
    seen = set()
    for mf in maps:
        base = os.path.basename(mf)
        if base.startswith("map2-"):
            tag = base[5:-4]
        else:
            tag = base[4:-4]
        if tag in seen:
            continue
        seen.add(tag)
        hist = read_map(mf)
        if not hist:
            continue
        p("### Карта: %s" % tag)
        p()
        for side, sname in ((0, "белые"), (1, "чёрные")):
            for kind, kname in (("stone", "камни (пересечения 7×7)"),
                                ("threat", "угрозы: на какие клетки (6×6)"),
                                ("closed", "сработавшие мины: клетки (6×6)")):
                if kind == "stone":
                    if not any(k[0] == "stone" and k[1] == side for k in hist):
                        continue
                    p("**%s, %s**" % (sname, kname))
                    p()
                    p("```")
                    p(grid_7(hist, side))
                    p("```")
                else:
                    if not any(k[0] == kind and k[1] == side for k in hist):
                        continue
                    p("**%s, %s**" % (sname, kname))
                    p()
                    p("```")
                    p(grid_8(hist, kind, side))
                    p("```")
                    t = top_cells(hist, kind, side)
                    if t:
                        p("топ: " + ", ".join("%s=%d" % x for x in t))
                        p()

    if md_out:
        with io.open(md_out, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()

# Глоссарий ShatMat

Единые термины для интерфейса, правил и гида на всех языках. Правило простое:
если термин есть здесь — в `lang/*.po` он переводится **только так**, без
синонимов. Это то, что можно проверить без носителя языка: одинаковость.

Проверка расхождений — `python tools/check_i18n.py`. Документ про
устройство кода — `docs/CODE_MAP.md`, для игрока — `README.md`.

| Русский | English | Deutsch | Español | Français | Türkçe | Что означает |
|---|---|---|---|---|---|---|
| партия | game | Partie | partida | partie | parti | одна игра от старта до результата |
| ход | move | Zug | jugada | coup | hamle | смена стороны хода; в шашках серия взятий — один ход |
| полуход | half-move | Halbzug | medio movimiento | demi-coup | yarım hamle | один ход одной стороны (в коде — `ply`) |
| смена природы | nature shift | Naturwechsel | cambio de naturaleza | changement de nature | doğa değişimi | переход шахматы ⇄ шашки |
| сумерки | twilight | Dämmerung | crepúsculo | crépuscule | alacakaranlık | сама анимация перехода и пауза перед ней |
| фаза | phase | Phase | fase | phase | faz | отрезок партии в одной природе |
| шахматы (природа) | chess | Schach | ajedrez | échecs | satranç | игра по шахматным правилам |
| шашки (природа) | checkers | Damespiel | damas | dames | dama | игра по шашечным правилам |
| шашка | checker | Stein | ficha | pion de dames | pul | простая фигура в шашечной природе |
| пешка | pawn | Bauer | peón | pion | piyon | фигура-пешка (в шашках рисуется шашкой) |
| дамка | checker king | Dame | dama | dame | dama | шашка, дошедшая до последнего ряда; летит по диагонали |
| король-шашка | king-checker | König-Stein | rey-ficha | roi-pion | şah-taşı | король в шашечной природе: ходит как дамка, его можно взять |
| конь | knight | Springer | caballo | cavalier | at | шахматный конь |
| слон | bishop | Läufer | alfil | fou | fil | шахматный слон |
| ладья | rook | Turm | torre | tour | kale | шахматная ладья |
| ферзь | queen | Dame | reina | dame | vezir | шахматный ферзь |
| король (шахматы) | king | König | rey | roi | şah | шахматный король; в шахматах его не берут — мат |
| взятие | capture | Schlag | captura | prise | vuruş | снятие чужой фигуры |
| серия взятий | capture chain | Schlagserie | cadena de capturas | enchaînement de prises | vuruş serisi | несколько взятий одной фигурой подряд |
| обязательное взятие | mandatory capture | Schlagzwang | captura obligatoria | prise obligatoire | zorunlu alma | если взятие есть, тихо ходить нельзя |
| коронация | promotion | Umwandlung | coronación | promotion | terfi | превращение шашки в дамку на последнем ряду |
| превращение | promotion | Verwandlung | transformación | transformation | dönüşüm | выбор фигуры для пешки на последнем ряду |
| шах | check | Schach | jaque | échec | şah | король под боем (в шашках — сигнал «короля могут взять») |
| мат | checkmate | Matt | mate | mat | mat | королю некуда уйти — победа |
| пат | stalemate | Patt | ahogado | pat | pat | ходов нет, но шаха нет; здесь не ничья, а повод для сумерек |
| пропуск | pass | Zug wird übersprungen | se pasa | passe | pas | в шашках нечем ходить — очередь переходит сопернику |
| ничья | draw | Remis | tablas | nulle | beraberlik | результат без победителя |
| код правил | rules code | Regeln-Code | código de reglas | code des règles | kurallar kodu | 8 символов `XXXX-XXXX`; компактный код приглашения — 4 символа |
| журнал партии | game log | Partie-Log | registro de la partida | journal de la partie | parti günlüğü | файл с записью ходов и правил |
| лог (короткая подпись) | log | Log | registro | journal | günlük | то же, что журнал партии: короткое слово в интерфейсе (кнопки, поля отчёта) |
| просмотр | review | Ansicht | revisión | revue | inceleme | режим листания партии или лога |
| правила партии | game rules | Partieregeln | reglas de la partida | règles de la partie | parti kuralları | настройки, общие для обеих сторон |
| демонстрация | demo | Demo | demostración | démo | gösterim | партия ИИ против ИИ до старта |
| гид | guide | Leitfaden | guía | guide | rehber | экран обучения: правила, фигуры, примеры |
| просмотр лога | log review | Log-Ansicht | revisión del registro | revue du journal | günlük incelemesi | листание сохранённой партии |

## Известные расхождения

Таблица выше — решение. Каталоги следуют ему не везде; ниже перечислено,
что именно расходится, чтобы правки были не «на глаз», а по списку.

1. **Дамка.** В подписях используется `checker king` / `Dame` / `dama` /
   `dame` / `dama`, но в текстах-объяснениях осталось транслитерированное
   `damka`: 9 строк в `en.po`, по 7 в `de.po`, `es.po`, `fr.po`, `tr.po`.
   Это главное расхождение: читатель видит два разных названия одной фигуры.
2. **Коронация.** Подпись «Коронация» переводится как `Promotion` (en, fr),
   `Umwandlung` (de), `Coronación` (es), `Terfi` (tr), а строка журнала
   «Коронация не-пешек» — как `Coronation`, `Krönung`, `Coronación`,
   `Couronnement`, `taçlanması`. В одном языке два слова на один термин.
3. **Шашка.** Подпись — `pion de dames` (fr) и `pul` (tr), а в объяснениях
   встречается `pion` и `taş`. По таблице канон — первый вариант.
4. **Название настройки «Дамки: все».** В подписи — `Checker kings: all`,
   `Damen: alle`, `Damas: todas`, `Dames : toutes`, `Dama: hepsi`, но в
   тексте гида осталось `«Damki : toutes»` и `«Damki: hepsi»`.

Пока расхождения не устранены, правило «переводится только так» действует
для новых строк; старые правятся отдельным проходом по `.po`.

## Как этим пользоваться

1. Перед добавлением новой строки в `lang/*.po` — свериться с таблицей.
2. Если термина нет, а он нужен в нескольких местах — сначала добавить его
   сюда (все шесть колонок), потом переводить строки.
3. Если перевод расходится с глоссарием — правится перевод, а не глоссарий:
   исключения фиксируются здесь отдельной пометкой.
4. После правок — `python tools/check_i18n.py` и `cargo test --offline`
   (тест `bundled_po_covers_all_msgids` проверяет полноту каталогов).

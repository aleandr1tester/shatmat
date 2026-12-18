# Глоссарий ShatMat

Единые термины для интерфейса, правил и гида на всех языках. Правило простое:
если термин есть здесь — в `lang/*.po` он переводится **только так**, без
синонимов (исключения перечислены в разделе «Термины и исключения»). Это то,
что можно проверить без носителя языка: одинаковость.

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
| дамка | checker king | Dame | dama | dame | dama | шашка, дошедшая до последнего ряда; летит по диагонали и сохраняет корону в следующих шашечных фазах |
| пешка-дамка | crowned pawn | gekrönter Bauer | peón coronado | pion couronné | taçlı piyon | пешка, ставшая дамкой; при переходе в шахматы — ферзь (чип «Пешка-дамка → ферзь») |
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
| код правил | rules code | Regeln-Code | código de reglas | code des règles | kurallar kodu | всегда 9 символов `XXXX-XXXXX` (45 бит); полный, без контрольной суммы, версия формата в битах 31–34; старые 7-символьные не принимаются |
| приглашение | invite code | Einladungscode | código de invitación | code d'invitation | davet kodu | 8 символов — только ID игрока; правила видны из маяка |
| журнал партии | game log | Partie-Log | registro de la partida | journal de la partie | parti günlüğü | файл с записью ходов и правил |
| лог (короткая подпись) | log | Log | registro | journal | günlük | то же, что журнал партии: короткое слово в интерфейсе (кнопки, поля отчёта) |
| просмотр | review | Ansicht | revisión | revue | inceleme | режим листания партии или лога |
| правила партии | game rules | Partieregeln | reglas de la partida | règles de la partie | parti kuralları | настройки, общие для обеих сторон |
| демонстрация | demo | Demo | demostración | démo | gösterim | партия ИИ против ИИ на стартовом экране; сайдбар показывает её ходы, часы и смену фаз, играет по текущим настройкам |
| гид | guide | Leitfaden | guía | guide | rehber | экран обучения: правила, фигуры, примеры |
| просмотр лога | log review | Log-Ansicht | revisión del registro | revue du journal | günlük incelemesi | листание сохранённой партии |

## Термины и исключения

Таблица выше — решение. Ниже — где каталоги от него отступают и почему.

1. **Дамка.** В `en` и `es` замена выполнена: `checker king` и `dama`.
   В `de`, `fr`, `tr` в текстах-объяснениях оставлено заимствование
   `damka`: `Dame` совпадает с ферзём, `dame` — с ферзём и названием игры,
   `dama` — с названием игры. Это осознанный различитель, а не пропуск;
   подписи при этом нативные.
2. **Коронация и превращение** согласованы. Коронация — `Coronation` /
   `Krönung` / `Coronación` / `Couronnement` / `Taçlanma`, одинаково
   в подписи и в строке журнала. Превращение пешки — `Promotion` /
   `Verwandlung` / `Transformación` / `Transformation` / `Dönüşüm`.
3. **Шашка — не расхождение.** В `tr` `pul` — шашка, а `taş` — любая
   фигура; во `fr` в подписях `pion de dames`, в тексте `pion`, где ясно
   из контекста.
4. **Настройка «Дамки: все».** Подписи: `Checker kings: all`,
   `Damen: alle`, `Damas: todas`, `Dames : toutes`, `Dama: hepsi`;
   упоминания в текстах приведены к ним.
   **Чип «Пешка-дамка → ферзь».** Подписи: `Crowned pawn → queen` /
   `Crowned pawn → pawn`, `Gekrönter Bauer → Dame` / `Gekrönter Bauer → Bauer`,
   `Peón coronado → reina` / `Peón coronado → peón`, `Pion couronné → dame` /
   `Pion couronné → pion`, `Taçlı piyon → vezir` / `Taçlı piyon → piyon`.
   В текстах пешка-дамка — `crowned pawn` / `gekrönter Bauer` /
   `peón coronado` / `pion couronné` / `taçlı piyon`.
5. **Английские king-checker и checker king** — разные термины:
   король-шашка и дамка. В текстах король называется `king-checker`,
   чтобы не путаться с `the king` (шахматным королём).

Правило «переводится только так» действует для новых строк; исключения
из пункта 1 — единственные постоянные.

## Как этим пользоваться

1. Перед добавлением новой строки в `lang/*.po` — свериться с таблицей.
2. Если термина нет, а он нужен в нескольких местах — сначала добавить его
   сюда (все шесть колонок), потом переводить строки.
3. Если перевод расходится с глоссарием — правится перевод, а не глоссарий:
   исключения фиксируются здесь отдельной пометкой.
4. После правок — `python tools/check_i18n.py` и `cargo test --offline`
   (тест `bundled_po_covers_all_msgids` проверяет полноту каталогов).
| режим партии | game mode | Spielmodus | modo de partida | mode de partie | oyun modu | один из трёх вариантов игры: сумерки, упрощённые шахматы или русские шашки |
| сумерки (гибрид) | modeshift (hybrid) | Dämmerung (Hybrid) | crepúsculo (híbrido) | crépuscule (hybride) | alacakaranlık (hibrit) | основной режим: природа фигур меняется по ходу партии |
| упрощённые шахматы XV века | simplified 15th-century chess | vereinfachtes Schach des 15. Jahrhunderts | ajedrez simplificado del siglo XV | échecs simplifiés du XVe siècle | 15. yüzyıl sadeleştirilmiş satrancı | режим шахмат без рокировки и взятия на проходе |
| русские шашки 8×8 | Russian checkers 8×8 | russisches Damespiel 8×8 | damas rusas 8×8 | dames russes 8×8 | Rus daması 8×8 | классический шашечный режим |
| бить только вперёд | capture forward only | nur vorwärts schlagen | capturar solo hacia delante | prise en avant seulement | yalnız ileri alma | вариант шашек: простые бьют только вперёд |
| ловушки | traps | Fallen | trampas | pièges | tuzaklar | прототип расширения «Сумерек»: камни за срубленные фигуры и ловушки из двух камней; что делает ловушка — задаёт режим (см. ниже) |
| камень (ловушки) | stone (traps) | Stein | piedra | pierre | taş | фишка-ловушка на пересечении доски; ставится вместо хода в шашках |
| ловушка | trap | Falle | trampa | piège | tuzak | два своих камня на диагонали клетки (на противоположных углах); что она делает с попавшейся фигурой — зависит от режима |
| ловушка «для всех» (мина) | «for all» trap (a mine) | Falle „für alle“ | trampa «para todos» | piège « pour tous » | «herkes için» tuzak | как мина: любая фигура, кроме короля, гибнет вместе с камнями; зона деактивируется |
| ловушка «антидамка» | «anti-damka» trap | Falle „Anti-Damka“ | trampa «antidama» | piège « anti-dame » | «anti-dama» tuzak | отнимает у дамки свободное передвижение: дамка становится простой шашкой, король теряет дамку; простая шашка гибнет; зона деактивируется |
| ловушка «задержание» (паутина) | «detention» trap (a web) | Falle „Festhalten“ (Spinnennetz) | trampa «retención» (telaraña) | piège « rétention » (toile) | «alıkoyma» tuzağı (ağ) | фигура замирает на клетке до смены фаз и не может ни ходить, ни бить; её можно срубить обычным взятием; камни остаются |
| ловушки соперника: видны / скрыты | opponent's traps: visible / hidden | Fallen des Gegners: sichtbar / versteckt | trampas del rival: visibles / ocultas | pièges de l’adversaire : visibles / cachés | rakip tuzakları: görünür / gizli | режим видимости (0.26.1): по умолчанию видны; при «скрыты» каждый видит только свои ловушки — чужие камни видны, а зоны и угрозы нет; ИИ тоже не видит ваших мин; в «вдвоём» не действует |
| нет хода — поражение | no move means a loss | kein Zug — Niederlage | sin jugada — derrota | pas de coup — défaite | hamle yok — yenilgi | правило шашек: у кого нет ходов, тот проиграл |
| настройки | settings | Einstellungen | ajustes | réglages | ayarlar | файл `settings.cfg` рядом с игрой, создаётся при первом запуске |
| Сумерки (гибрид) | ModeShift (hybrid) | ModeShift (Hybrid) | ModeShift (híbrido) | ModeShift (hybride) | ModeShift (hibrit) | основной режим: природа фигур меняется по ходу партии; по-русски режим называется «Сумерки», в остальных языках — ModeShift |

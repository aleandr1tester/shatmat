// ShatMat DOM-версия (docs/web/v2): интерфейс на HTML/CSS поверх wasm-ядра
// (`pkg/core.js`). Правила, ходы, часы, код правил и лог — в Rust (web_core);
// ИИ — в Web Worker (../ai_worker.js); сеть — net.js (тот же релей).

import init, { Core } from './pkg/core.js?v=ee35c130';
import { Sound } from './audio.js';
import * as Net from './net.js';

const $ = (id) => document.getElementById(id);
const el = {};

const DIFFS = ['easy', 'medium', 'hard', 'expert'];
const DIFF_LABEL = { easy: 'легко', medium: 'средне', hard: 'сложно', expert: 'эксперт' };
const DIFF_IDX = { easy: 0, medium: 1, hard: 2, expert: 3 };
const AI_BUDGET = { easy: 0, medium: 750, hard: 2500, expert: 6000 };
const KIND_FILE = { p: 'pawn', n: 'knight', b: 'bishop', r: 'rook', q: 'queen', k: 'king' };
const PHASE_FILE_LABEL = { chess: 'шахматы', checkers: 'шашки' };
const LANGS = ['ru', 'en', 'es', 'de', 'fr', 'tr'];

// Строки, которых нет в общих .po-каталогах (новые для DOM-оболочки).
const EXTRA = {
  en: {
    'canvas-версия': 'canvas version', 'бета': 'beta', 'на главную': 'home',
    'Создать комнату': 'Create room', 'Войти по коду': 'Join by code', 'код комнаты': 'room code',
    'Код комнаты': 'Room code', 'Ссылка-приглашение': 'Invite link', 'Отменить ожидание': 'Cancel waiting',
    'Отменить': 'Cancel', 'Чат': 'Chat', 'сообщение…': 'message…', 'Отправить': 'Send',
    'Продолжить': 'Resume', 'Принять ничью': 'Accept draw', 'Принять реванш': 'Accept rematch',
    'Отклонить': 'Decline', 'В меню': 'Menu', 'Скачать лог': 'Download log', 'Лог скачан': 'Log downloaded',
    'Превращение пешки': 'Pawn promotion', 'Выберите фигуру': 'Choose a piece', 'Сетевая игра': 'Network game',
    'Компьютер думает…': 'Computer is thinking…', 'Ждём соперника…': 'Waiting for opponent…',
    'Победа белых': 'White wins', 'Победа чёрных': 'Black wins',
    'Связь потеряна…': 'Connection lost…', 'Соперник вышел из игры': 'Opponent left the game',
    'Соперник не вернулся — партия завершена': 'Opponent did not return — game over',
    'Соперник вернулся — партия продолжается': 'Opponent is back — game continues',
    'Соперник вернулся…': 'Opponent is back…', 'Партия начинается…': 'Game is starting…',
    'Партия началась': 'Game started', 'Партия окончена': 'Game over',
    'Комната занята — попросите новый код': 'Room is full — ask for a new code',
    'Не удалось подключиться к серверу игры': 'Could not connect to the game server',
    'Неверный код комнаты': 'Invalid room code', 'Код скопирован': 'Code copied',
    'Ссылка скопирована': 'Link copied', 'Скопировать': 'Copy',
    'Создание комнаты…': 'Creating room…', 'Подключение к комнате {code}…': 'Connecting to room {code}…',
    'Комната {code}': 'Room {code}', 'комната {code}': 'room {code}', 'Комната': 'Room',
    'ваш ход': 'your turn', 'ход соперника': 'opponent’s turn', 'ждём соперника': 'waiting for opponent',
    'Партия на паузе — нажмите «Продолжить»': 'Game is paused — press “Resume”',
    'Нажмите «Продолжить» или пробел': 'Press “Resume” or Space',
    'Сумерки': 'Twilight', 'смена через {n} х.': '{n} moves to switch', 'смена по времени': 'time-based switch',
    'автосмена': 'auto switch', 'часы фазы': 'phase clock', 'время хода': 'move time', 'без таймера': 'no timer',
    'срублено': 'captured', 'Шах!': 'Check!', 'Авто': 'Auto',
    'Создать комнату или войти по коду': 'Create a room or join by code',
    'Сетевая игра использует наш сервер Cloudflare; если он недоступен — остаются партии вдвоём и с компьютером.':
      'Online play uses our Cloudflare relay; if it is unreachable, hotseat and computer games still work.',
    'Оба игрока ходят на этом устройстве.': 'Both players move on this device.',
    'Компьютер играет за соперника; силу выберите выше.': 'The computer plays the opponent; choose strength above.',
    'Создайте комнату или войдите по коду — ссылкой удобнее поделиться.':
      'Create a room or join by code — a link is easier to share.',
    'В игре с компьютером вы играете выбранной стороной.': 'Against the computer you play the chosen side.',
    'Правила, часы и сторона хоста передаются гостю при подключении.':
      'Host rules, clocks and side are passed to the guest on connect.',
    'Логи хранятся в памяти до конца сессии; журнал можно скачать .txt.': 'Logs live in memory for the session; you can download a .txt.',
    'Скачать .txt': 'Download .txt', 'Журнал': 'Log', 'Открыть журнал': 'Open log',
    'Пешка → выбор фигуры': 'Pawn → choose piece', 'Пешка → всегда ферзь': 'Pawn → always queen',
    'Обязательное взятие': 'Mandatory capture', 'Максимальная цепочка': 'Longest capture chain',
    'Дамки: все фигуры': 'Kings: all pieces', 'Дамки: только пешки': 'Kings: pawns only',
    'Король уходит от боя': 'King may escape attack', 'Пешка-дамка → ферзь': 'Pawn-king → queen',
    'Бить только вперёд': 'Capture forward only', 'Нет хода — поражение': 'No move — loss',
    'Нет хода — ничья': 'No move — draw', 'Превращение в бою завершает ход': 'Capture promotion ends move',
    'Таймер хода в классике': 'Move timer in classic', 'Подсказка до смены: видна': 'Switch hint: visible',
    'Подсказка до смены: скрыта': 'Switch hint: hidden', 'Фазу заканчивает начинающий: да': 'Starter ends phase: yes',
    'Фазу заканчивает начинающий: нет': 'Starter ends phase: no',
    'ДЛИНА ФАЗЫ · ПОЛНЫХ ХОДОВ': 'PHASE LENGTH · FULL MOVES', 'ДЛИНА ФАЗЫ · СЕКУНДЫ': 'PHASE LENGTH · SECONDS',
    'МАКСИМУМ АВТОСМЕНЫ': 'AUTO-SWITCH MAX', 'ВРЕМЯ ХОДА': 'MOVE TIME', 'ЗВУК И МУЗЫКА': 'SOUND & MUSIC',
    'ИНТЕРФЕЙС': 'INTERFACE', 'ПРАВИЛА ПАРТИИ': 'GAME RULES', 'Язык': 'Language',
    'Настройки': 'Settings', 'Готово': 'Done', 'Применить': 'Apply',
    'компьютер': 'computer', 'Ход белых': 'White to move', 'Ход чёрных': 'Black to move', 'DOM-оболочка': 'DOM shell',
    'вы': 'you', 'соперник': 'opponent', 'прервана': 'abandoned', 'закрыт вами': 'closed by you',
    'Вы поставили паузу': 'You paused', 'Вы сняли паузу': 'You resumed', 'Соперник поставил паузу': 'Opponent paused',
    'Соперник снял паузу': 'Opponent resumed', 'Вы предложили ничью': 'You offered a draw',
    'Соперник предлагает ничью': 'Opponent offers a draw', 'Ничья по согласию': 'Draw by agreement',
    'Вы отклонили ничью': 'You declined the draw', 'Соперник отклонил ничью': 'Opponent declined the draw',
    'Вы предложили реванш': 'You offered a rematch', 'Соперник предлагает реванш': 'Opponent offers a rematch',
    'Соперник отклонил реванш': 'Opponent declined the rematch', 'Ждём начала реванша…': 'Waiting for rematch…',
    'Вы отклонили реванш': 'You declined the rematch', 'Вы сдались': 'You resigned', 'Соперник сдался': 'Opponent resigned',
    'Позиции разошлись — партия остановлена': 'Positions diverged — game stopped', 'Соперник отключился': 'Opponent disconnected',
    'Не удалось продолжить партию': 'Could not resume the game', 'Лог пуст': 'Log is empty',
    'Фазу заканчивает начинающий': 'Starter ends the phase', 'Превращение': 'Promotion',
    'шахматы': 'chess', 'шашки': 'checkers', 'белые': 'white', 'чёрные': 'black',
    'Правила': 'Rules', 'Закрыть': 'Close', 'Копировать': 'Copy',
    'Поменяться цветами': 'Swap colors',
    'Ждём хоста…': 'Waiting for host…',
    'Подключение…': 'Connecting…',
    'Смена фаз': 'Phase switching',
    'Цепочка: максимальная': 'Chain: longest',
  },
  es: {
    'компьютер': 'computadora', 'Ход белых': 'Juegan las blancas', 'Ход чёрных': 'Juegan las negras', 'DOM-оболочка': 'Interfaz DOM', 'вы': 'tú', 'соперник': 'rival', 'прервана': 'interrumpida',
    'canvas-версия': 'versión canvas', 'бета': 'beta', 'на главную': 'inicio',
    'Создать комнату': 'Crear sala', 'Войти по коду': 'Entrar por código', 'код комнаты': 'código de sala',
    'Код комнаты': 'Código de sala', 'Ссылка-приглашение': 'Enlace de invitación', 'Отменить ожидание': 'Cancelar espera',
    'Отменить': 'Cancelar', 'Чат': 'Chat', 'сообщение…': 'mensaje…', 'Отправить': 'Enviar', 'Продолжить': 'Continuar',
    'Принять ничью': 'Aceptar tablas', 'Принять реванш': 'Aceptar revancha', 'Отклонить': 'Rechazar',
    'В меню': 'Menú', 'Скачать лог': 'Descargar registro', 'Превращение пешки': 'Promoción del peón',
    'Выберите фигуру': 'Elija una pieza', 'Сетевая игра': 'Juego en red', 'Компьютер думает…': 'La computadora piensa…',
    'Ждём соперника…': 'Esperando al rival…', 'Победа белых': 'Ganan las blancas', 'Победа чёрных': 'Ganan las negras',
    'Связь потеряна…': 'Conexión perdida…', 'Соперник вышел из игры': 'El rival abandonó la partida',
    'Партия началась': 'Partida iniciada', 'Партия окончена': 'Partida terminada', 'Чат': 'Chat',
    'Сумерки': 'Crepúsculo', 'Шах!': '¡Jaque!', 'срублено': 'capturadas',
    'Поменяться цветами': 'Cambiar colores', 'Вы сдались': 'Te has rendido', 'Соперник сдался': 'El rival se rindió',
    'Авто': 'Auto',
    'Бить только вперёд': 'Capturar solo hacia adelante',
    'Вы отклонили ничью': 'Rechazaste las tablas',
    'Вы отклонили реванш': 'Rechazaste la revancha',
    'Вы поставили паузу': 'Has puesto pausa',
    'Вы предложили ничью': 'Ofreciste tablas',
    'Вы предложили реванш': 'Ofreciste la revancha',
    'Вы сняли паузу': 'Has quitado la pausa',
    'ДЛИНА ФАЗЫ · СЕКУНДЫ': 'DURACIÓN DE LA FASE · SEGUNDOS',
    'Дамки: все фигуры': 'Damas: todas las piezas',
    'Дамки: только пешки': 'Damas: solo peones',
    'Ждём начала реванша…': 'Esperando el inicio de la revancha…',
    'Ждём хоста…': 'Esperando al anfitrión…',
    'ЗВУК И МУЗЫКА': 'SONIDO Y MÚSICA',
    'ИНТЕРФЕЙС': 'INTERFAZ',
    'Комната занята — попросите новый код': 'Sala ocupada — pida un código nuevo',
    'Компьютер играет за соперника; силу выберите выше.': 'El ordenador juega por el rival; elija la fuerza arriba.',
    'Лог пуст': 'El registro está vacío',
    'Лог скачан': 'Registro descargado',
    'Логи хранятся в памяти до конца сессии; журнал можно скачать .txt.': 'Los registros se guardan en memoria hasta el final de la sesión; el diario se puede descargar en .txt.',
    'МАКСИМУМ АВТОСМЕНЫ': 'MÁXIMO DE AUTOCAMBIO',
    'Нажмите «Продолжить» или пробел': 'Pulse «Continuar» o la barra espaciadora',
    'Не удалось подключиться к серверу игры': 'No se pudo conectar al servidor del juego',
    'Неверный код комнаты': 'Código de sala incorrecto',
    'Нет хода — ничья': 'Sin movimientos — tablas',
    'Нет хода — поражение': 'Sin movimientos — derrota',
    'Ничья по согласию': 'Tablas por acuerdo',
    'Оба игрока ходят на этом устройстве.': 'Ambos jugadores juegan en este dispositivo.',
    'Партия на паузе — нажмите «Продолжить»': 'Partida en pausa — pulse «Continuar»',
    'Партия начинается…': 'La partida comienza…',
    'Пешка → всегда ферзь': 'Peón → siempre reina',
    'Пешка → выбор фигуры': 'Peón → elegir pieza',
    'Подключение к комнате {code}…': 'Conectando a la sala {code}…',
    'Подключение…': 'Conectando…',
    'Превращение в бою завершает ход': 'La promoción en captura termina el movimiento',
    'Сетевая игра использует наш сервер Cloudflare; если он недоступен — остаются партии вдвоём и с компьютером.': 'El juego en línea usa nuestro servidor Cloudflare; si no está disponible, quedan las partidas para dos y contra el ordenador.',
    'Смена фаз': 'Cambio de fases',
    'Создайте комнату или войдите по коду — ссылкой удобнее поделиться.': 'Cree una sala o entre con un código — es más fácil compartir un enlace.',
    'Создание комнаты…': 'Creando sala…',
    'Соперник вернулся…': 'El rival ha vuelto…',
    'Соперник не вернулся — партия завершена': 'El rival no volvió — partida terminada',
    'Соперник отклонил реванш': 'El rival rechazó la revancha',
    'Соперник отключился': 'El rival se desconectó',
    'Соперник поставил паузу': 'El rival ha puesto pausa',
    'Соперник снял паузу': 'El rival ha quitado la pausa',
    'Ссылка скопирована': 'Enlace copiado',
    'Таймер хода в классике': 'Temporizador de jugada en clásico',
    'Цепочка: максимальная': 'Cadena: máxima',
    'Язык': 'Idioma',
    'автосмена': 'autocambio',
    'без таймера': 'sin temporizador',
    'ваш ход': 'su turno',
    'время хода': 'tiempo de jugada',
    'комната {code}': 'sala {code}',
    'смена по времени': 'cambio por tiempo',
    'ход соперника': 'turno del rival',
  },
  de: {
    'компьютер': 'Computer', 'Ход белых': 'Weiß am Zug', 'Ход чёрных': 'Schwarz am Zug', 'DOM-оболочка': 'DOM-Oberfläche', 'вы': 'Sie', 'соперник': 'Gegner', 'прервана': 'abgebrochen',
    'canvas-версия': 'Canvas-Version', 'бета': 'Beta', 'на главную': 'Startseite',
    'Создать комнату': 'Raum erstellen', 'Войти по коду': 'Mit Code beitreten', 'код комнаты': 'Raumcode',
    'Код комнаты': 'Raumcode', 'Ссылка-приглашение': 'Einladungslink', 'Отменить ожидание': 'Warten abbrechen',
    'Отменить': 'Abbrechen', 'Чат': 'Chat', 'сообщение…': 'Nachricht…', 'Отправить': 'Senden', 'Продолжить': 'Weiter',
    'Принять ничью': 'Remis annehmen', 'Принять реванш': 'Revanche annehmen', 'Отклонить': 'Ablehnen',
    'В меню': 'Menü', 'Скачать лог': 'Log herunterladen', 'Превращение пешки': 'Bauernumwandlung',
    'Выберите фигуру': 'Figur wählen', 'Сетевая игра': 'Netzwerkspiel', 'Компьютер думает…': 'Computer denkt…',
    'Ждём соперника…': 'Warte auf Gegner…', 'Победа белых': 'Weiß gewinnt', 'Победа чёрных': 'Schwarz gewinnt',
    'Связь потеряна…': 'Verbindung verloren…', 'Соперник вышел из игры': 'Gegner hat das Spiel verlassen',
    'Партия началась': 'Partie begonnen', 'Партия окончена': 'Partie beendet', 'Сумерки': 'Dämmerung',
    'Шах!': 'Schach!', 'срублено': 'geschlagen',
    'Поменяться цветами': 'Farben tauschen', 'Вы сдались': 'Du hast aufgegeben', 'Соперник сдался': 'Gegner hat aufgegeben',
    'Авто': 'Auto',
    'Бить только вперёд': 'Nur vorwärts schlagen',
    'Вы отклонили ничью': 'Du hast Remis abgelehnt',
    'Вы отклонили реванш': 'Du hast die Revanche abgelehnt',
    'Вы поставили паузу': 'Du hast pausiert',
    'Вы предложили ничью': 'Du hast Remis angeboten',
    'Вы предложили реванш': 'Du hast eine Revanche angeboten',
    'Вы сняли паузу': 'Du hast die Pause beendet',
    'ДЛИНА ФАЗЫ · СЕКУНДЫ': 'PHASENLÄNGE · SEKUNDEN',
    'Дамки: все фигуры': 'Damen: alle Figuren',
    'Дамки: только пешки': 'Damen: nur Bauern',
    'Ждём начала реванша…': 'Warte auf den Start der Revanche…',
    'Ждём хоста…': 'Warte auf den Host…',
    'ЗВУК И МУЗЫКА': 'TON UND MUSIK',
    'ИНТЕРФЕЙС': 'OBERFLÄCHE',
    'Комната занята — попросите новый код': 'Raum besetzt — bitte neuen Code erfragen',
    'Компьютер играет за соперника; силу выберите выше.': 'Der Computer spielt den Gegner; wählen Sie die Stärke oben.',
    'Лог пуст': 'Protokoll ist leer',
    'Лог скачан': 'Protokoll heruntergeladen',
    'Логи хранятся в памяти до конца сессии; журнал можно скачать .txt.': 'Protokolle bleiben bis Sitzungsende im Speicher; das Journal lässt sich als .txt herunterladen.',
    'МАКСИМУМ АВТОСМЕНЫ': 'AUTOWECHSEL MAXIMUM',
    'Нажмите «Продолжить» или пробел': '„Weiter“ oder Leertaste drücken',
    'Не удалось подключиться к серверу игры': 'Verbindung zum Spielserver fehlgeschlagen',
    'Неверный код комнаты': 'Falscher Raumcode',
    'Нет хода — ничья': 'Kein Zug — Remis',
    'Нет хода — поражение': 'Kein Zug — Niederlage',
    'Ничья по согласию': 'Remis vereinbart',
    'Оба игрока ходят на этом устройстве.': 'Beide Spieler ziehen auf diesem Gerät.',
    'Партия на паузе — нажмите «Продолжить»': 'Partie pausiert — „Weiter“ drücken',
    'Партия начинается…': 'Partie beginnt…',
    'Пешка → всегда ферзь': 'Bauer → immer Dame',
    'Пешка → выбор фигуры': 'Bauer → Figur wählen',
    'Подключение к комнате {code}…': 'Verbinde mit Raum {code}…',
    'Подключение…': 'Verbinde…',
    'Превращение в бою завершает ход': 'Umwandlung beim Schlagen beendet den Zug',
    'Сетевая игра использует наш сервер Cloudflare; если он недоступен — остаются партии вдвоём и с компьютером.': 'Das Online-Spiel nutzt unseren Cloudflare-Server; ist er nicht erreichbar, bleiben Partien zu zweit und gegen den Computer.',
    'Смена фаз': 'Phasenwechsel',
    'Создайте комнату или войдите по коду — ссылкой удобнее поделиться.': 'Erstellen Sie einen Raum oder treten Sie mit Code bei — ein Link ist leichter zu teilen.',
    'Создание комнаты…': 'Raum wird erstellt…',
    'Соперник вернулся…': 'Gegner ist zurück…',
    'Соперник не вернулся — партия завершена': 'Gegner ist nicht zurückgekehrt — Partie beendet',
    'Соперник отклонил реванш': 'Gegner hat die Revanche abgelehnt',
    'Соперник отключился': 'Gegner hat die Verbindung getrennt',
    'Соперник поставил паузу': 'Gegner hat pausiert',
    'Соперник снял паузу': 'Gegner hat die Pause beendet',
    'Ссылка скопирована': 'Link kopiert',
    'Таймер хода в классике': 'Zug-Timer im Klassik-Modus',
    'Цепочка: максимальная': 'Kette: längste',
    'Язык': 'Sprache',
    'автосмена': 'Autowechsel',
    'без таймера': 'ohne Timer',
    'ваш ход': 'Ihr Zug',
    'время хода': 'Zugzeit',
    'комната {code}': 'Raum {code}',
    'смена по времени': 'Wechsel nach Zeit',
    'ход соперника': 'Gegner ist am Zug',
  },
  fr: {
    'компьютер': 'ordinateur', 'Ход белых': 'Aux blancs de jouer', 'Ход чёрных': 'Aux noirs de jouer', 'DOM-оболочка': 'Interface DOM', 'вы': 'vous', 'соперник': 'adversaire', 'прервана': 'interrompue',
    'canvas-версия': 'version canvas', 'бета': 'bêta', 'на главную': 'accueil',
    'Создать комнату': 'Créer une salle', 'Войти по коду': 'Rejoindre par code', 'код комнаты': 'code de la salle',
    'Код комнаты': 'Code de la salle', 'Ссылка-приглашение': "Lien d'invitation", 'Отменить ожидание': "Annuler l'attente",
    'Отменить': 'Annuler', 'Чат': 'Chat', 'сообщение…': 'message…', 'Отправить': 'Envoyer', 'Продолжить': 'Reprendre',
    'Принять ничью': 'Accepter la nulle', 'Принять реванш': 'Accepter la revanche', 'Отклонить': 'Refuser',
    'В меню': 'Menu', 'Скачать лог': 'Télécharger le journal', 'Превращение пешки': 'Promotion du pion',
    'Выберите фигуру': 'Choisissez une pièce', 'Сетевая игра': 'Jeu en réseau', "Компьютер думает…": "L'ordinateur réfléchit…",
    'Ждём соперника…': "En attente de l'adversaire…", 'Победа белых': 'Les blancs gagnent', 'Победа чёрных': 'Les noirs gagnent',
    'Связь потеряна…': 'Connexion perdue…', "Соперник вышел из игры": "L'adversaire a quitté la partie",
    'Партия началась': 'Partie commencée', 'Партия окончена': 'Partie terminée', 'Сумерки': 'Crépuscule',
    'Шах!': 'Échec !', 'срублено': 'capturées',
    'Поменяться цветами': 'Échanger les couleurs', 'Вы сдались': 'Vous avez abandonné', 'Соперник сдался': "L'adversaire a abandonné",
    'Авто': 'Auto',
    'Бить только вперёд': 'Prise en avant uniquement',
    'Вы отклонили ничью': 'Vous avez refusé la nulle',
    'Вы отклонили реванш': 'Vous avez refusé la revanche',
    'Вы поставили паузу': 'Vous avez mis en pause',
    'Вы предложили ничью': 'Vous avez proposé la nulle',
    'Вы предложили реванш': 'Vous avez proposé une revanche',
    'Вы сняли паузу': 'Vous avez repris',
    'ДЛИНА ФАЗЫ · СЕКУНДЫ': 'DURÉE DE LA PHASE · SECONDES',
    'Дамки: все фигуры': 'Dames : toutes les pièces',
    'Дамки: только пешки': 'Dames : pions uniquement',
    'Ждём начала реванша…': 'En attente du début de la revanche…',
    'Ждём хоста…': 'En attente de l’hôte…',
    'ЗВУК И МУЗЫКА': 'SON ET MUSIQUE',
    'ИНТЕРФЕЙС': 'INTERFACE',
    'Комната занята — попросите новый код': 'Salle occupée — demandez un nouveau code',
    'Компьютер думает…': 'L’ordinateur réfléchit…',
    'Компьютер играет за соперника; силу выберите выше.': 'L’ordinateur joue le rival ; choisissez la force ci-dessus.',
    'Лог пуст': 'Le journal est vide',
    'Лог скачан': 'Journal téléchargé',
    'Логи хранятся в памяти до конца сессии; журнал можно скачать .txt.': 'Les journaux restent en mémoire jusqu’à la fin de la session ; le journal peut être téléchargé en .txt.',
    'МАКСИМУМ АВТОСМЕНЫ': 'MAXIMUM D’AUTOCHANGEMENT',
    'Нажмите «Продолжить» или пробел': 'Appuyez sur « Reprendre » ou sur Espace',
    'Не удалось подключиться к серверу игры': 'Impossible de se connecter au serveur du jeu',
    'Неверный код комнаты': 'Code de salle incorrect',
    'Нет хода — ничья': 'Aucun coup — nulle',
    'Нет хода — поражение': 'Aucun coup — défaite',
    'Ничья по согласию': 'Nulle par accord',
    'Оба игрока ходят на этом устройстве.': 'Les deux joueurs jouent sur cet appareil.',
    'Партия на паузе — нажмите «Продолжить»': 'Partie en pause — appuyez sur « Reprendre »',
    'Партия начинается…': 'La partie commence…',
    'Пешка → всегда ферзь': 'Pion → toujours dame',
    'Пешка → выбор фигуры': 'Pion → choisir la pièce',
    'Подключение к комнате {code}…': 'Connexion à la salle {code}…',
    'Подключение…': 'Connexion…',
    'Превращение в бою завершает ход': 'La promotion en prise termine le coup',
    'Сетевая игра использует наш сервер Cloudflare; если он недоступен — остаются партии вдвоём и с компьютером.': 'Le jeu en ligne utilise notre serveur Cloudflare ; s’il est indisponible, les parties à deux et contre l’ordinateur restent possibles.',
    'Смена фаз': 'Changement de phase',
    'Создайте комнату или войдите по коду — ссылкой удобнее поделиться.': 'Créez une salle ou entrez un code — un lien est plus facile à partager.',
    'Создание комнаты…': 'Création de la salle…',
    'Соперник вернулся…': 'Le rival est revenu…',
    'Соперник не вернулся — партия завершена': 'Le rival n’est pas revenu — partie terminée',
    'Соперник отклонил реванш': 'Le rival a refusé la revanche',
    'Соперник отключился': 'Le rival s’est déconnecté',
    'Соперник поставил паузу': 'Le rival a mis en pause',
    'Соперник снял паузу': 'Le rival a repris',
    'Ссылка скопирована': 'Lien copié',
    'Таймер хода в классике': 'Minuteur de coup en classique',
    'Цепочка: максимальная': 'Chaîne : maximale',
    'Язык': 'Langue',
    'автосмена': 'autochangement',
    'без таймера': 'sans minuteur',
    'ваш ход': 'à vous de jouer',
    'время хода': 'temps par coup',
    'комната {code}': 'salle {code}',
    'смена по времени': 'changement par temps',
    'ход соперника': 'au rival de jouer',
  },
  tr: {
    'компьютер': 'bilgisayar', 'Ход белых': 'Sıra beyazlarda', 'Ход чёрных': 'Sıra siyahlarda', 'DOM-оболочка': 'DOM arayüzü', 'вы': 'siz', 'соперник': 'rakip', 'прервана': 'yarıda kaldı',
    'canvas-версия': 'canvas sürümü', 'бета': 'beta', 'на главную': 'ana sayfa',
    'Создать комнату': 'Oda oluştur', 'Войти по коду': 'Kodla katıl', 'код комнаты': 'oda kodu',
    'Код комнаты': 'Oda kodu', 'Ссылка-приглашение': 'Davet bağlantısı', 'Отменить ожидание': 'Beklemeyi iptal et',
    'Отменить': 'İptal', 'Чат': 'Sohbet', 'сообщение…': 'mesaj…', 'Отправить': 'Gönder', 'Продолжить': 'Devam et',
    'Принять ничью': 'Beraberliği kabul et', 'Принять реванш': 'Rövanşı kabul et', 'Отклонить': 'Reddet',
    'В меню': 'Menü', 'Скачать лог': 'Günlüğü indir', 'Превращение пешки': 'Piyon terfisi',
    'Выберите фигуру': 'Bir taş seçin', 'Сетевая игра': 'Ağ oyunu', 'Компьютер думает…': 'Bilgisayar düşünüyor…',
    'Ждём соперника…': 'Rakip bekleniyor…', 'Победа белых': 'Beyazlar kazanır', 'Победа чёрных': 'Siyahlar kazanır',
    'Связь потеряна…': 'Bağlantı koptu…', 'Соперник вышел из игры': 'Rakip oyundan çıktı',
    'Партия началась': 'Parti başladı', 'Партия окончена': 'Parti bitti', 'Сумерки': 'Alacakaranlık',
    'Шах!': 'Şah!', 'срублено': 'alınanlar',
    'Поменяться цветами': 'Renkleri değiştir', 'Вы сдались': 'Teslim oldunuz', 'Соперник сдался': 'Rakip teslim oldu',
    'Авто': 'Otomatik',
    'Бить только вперёд': 'Yalnızca ileri vur',
    'Вы отклонили ничью': 'Beraberliği reddettiniz',
    'Вы отклонили реванш': 'Rövanşı reddettiniz',
    'Вы поставили паузу': 'Duraklattınız',
    'Вы предложили ничью': 'Beraberlik teklif ettiniz',
    'Вы предложили реванш': 'Rövanş teklif ettiniz',
    'Вы сняли паузу': 'Duraklatmayı kaldırdınız',
    'ДЛИНА ФАЗЫ · СЕКУНДЫ': 'FAZ SÜRESİ · SANİYE',
    'Дамки: все фигуры': 'Dama: tüm taşlar',
    'Дамки: только пешки': 'Dama: yalnızca piyonlar',
    'Ждём начала реванша…': 'Rövanşın başlaması bekleniyor…',
    'Ждём хоста…': 'Ev sahibi bekleniyor…',
    'ЗВУК И МУЗЫКА': 'SES VE MÜZİK',
    'ИНТЕРФЕЙС': 'ARAYÜZ',
    'Комната занята — попросите новый код': 'Oda dolu — yeni kod isteyin',
    'Компьютер играет за соперника; силу выберите выше.': 'Bilgisayar rakibin yerine oynar; gücü yukarıdan seçin.',
    'Лог пуст': 'Günlük boş',
    'Лог скачан': 'Günlük indirildi',
    'Логи хранятся в памяти до конца сессии; журнал можно скачать .txt.': 'Günlükler oturum sonuna kadar bellekte tutulur; günlük .txt olarak indirilebilir.',
    'МАКСИМУМ АВТОСМЕНЫ': 'OTO DEĞİŞİM ÜST SINIRI',
    'Нажмите «Продолжить» или пробел': '«Devam et» veya boşluk tuşuna basın',
    'Не удалось подключиться к серверу игры': 'Oyun sunucusuna bağlanılamadı',
    'Неверный код комнаты': 'Oda kodu hatalı',
    'Нет хода — ничья': 'Hamle yok — beraberlik',
    'Нет хода — поражение': 'Hamle yok — yenilgi',
    'Ничья по согласию': 'Anlaşmayla beraberlik',
    'Оба игрока ходят на этом устройстве.': 'İki oyuncu da bu cihazda oynar.',
    'Партия на паузе — нажмите «Продолжить»': 'Parti duraklatıldı — «Devam et»e basın',
    'Партия начинается…': 'Parti başlıyor…',
    'Пешка → всегда ферзь': 'Piyon → her zaman vezir',
    'Пешка → выбор фигуры': 'Piyon → taş seç',
    'Подключение к комнате {code}…': '{code} odasına bağlanılıyor…',
    'Подключение…': 'Bağlanılıyor…',
    'Превращение в бою завершает ход': 'Vuruşta terfi hamleyi bitirir',
    'Сетевая игра использует наш сервер Cloudflare; если он недоступен — остаются партии вдвоём и с компьютером.': 'Çevrimiçi oyun Cloudflare sunucumuzu kullanır; sunucuya ulaşılamazsa iki kişilik ve bilgisayara karşı partiler kalır.',
    'Смена фаз': 'Faz değişimi',
    'Создайте комнату или войдите по коду — ссылкой удобнее поделиться.': 'Oda oluşturun veya kodla katılın — bağlantı paylaşmak daha kolay.',
    'Создание комнаты…': 'Oda oluşturuluyor…',
    'Соперник вернулся…': 'Rakip geri döndü…',
    'Соперник не вернулся — партия завершена': 'Rakip dönmedi — parti bitti',
    'Соперник отклонил реванш': 'Rakip rövanşı reddetti',
    'Соперник отключился': 'Rakip bağlantıyı kesti',
    'Соперник поставил паузу': 'Rakip duraklattı',
    'Соперник снял паузу': 'Rakip duraklatmayı kaldırdı',
    'Ссылка скопирована': 'Bağlantı kopyalandı',
    'Таймер хода в классике': 'Klasikte hamle zamanlayıcısı',
    'Цепочка: максимальная': 'Zincir: en uzun',
    'Язык': 'Dil',
    'автосмена': 'oto değişim',
    'без таймера': 'zamanlayıcı yok',
    'ваш ход': 'sıra sizde',
    'время хода': 'hamle süresi',
    'комната {code}': 'oda {code}',
    'смена по времени': 'zamana göre değişim',
    'ход соперника': 'rakip oynuyor',
  },
};

const DEFAULT_RULES = {
  nature: 'hybrid', phaseMode: 'by_moves', chessLen: 20, checkersLen: 10, autoMax: 60, moveTime: 60,
  chessMoves: 6, checkersMoves: 4, promotion: true, mandatoryCapture: true, crownNonPawns: true,
  damkaPawnQueen: true, maxChain: false, kingEscape: true, starterEnds: true, captureForward: false,
  noMoveLoss: true, promotionEndsChain: true, moveTimer: false, hideSwitchHint: false,
};
const DEFAULT_SETTINGS = {
  mode: 'computer', difficulty: 'medium', humanSide: 'w', rules: { ...DEFAULT_RULES },
  sound: true, soundVol: 21, music: false, musicVol: 12,
  hostBlack: false, chatInPause: true, greet: '', hints: 0,
};
const SETTINGS_COOKIE = 'shatmat.v2';

let core = null;
// Второе ядро — для демо-партии ИИ–ИИ в лобби (аттракт-режим, как в canvas).
let demoCore = null;
const demo = { active: false, gen: 0, wanted: false, result: null, start: 0, snap: null, finishedAt: 0, movesKey: '' };
let rulesOpen = false; // карточка «Правила партии» в сайдбаре лобби (как в canvas)
let trCache = new Map();
let settings = { ...DEFAULT_SETTINGS, rules: { ...DEFAULT_RULES } };
let game = {
  active: false, mode: 'hotseat', humanSide: 'w', aiSide: null, mySide: null, difficulty: 'medium',
  startedAt: '', logMode: '', logWritten: false, lastLog: null, interrupted: '',
  snap: null, prevPhase: null,
  aiGen: 0, aiWanted: false, aiResult: null, aiStart: 0,
  localMove: null,
  net: null,
  drawOffer: false, drawPending: false,
  rematchOffer: null, rematchPending: false, rematchSwap: false,
  peerPicked: null, lastPicked: null,
  chat: [],
  lastMoveKey: '', lastCapKey: '', lastChatKey: '', phaseClass: '',
};
const sound = new Sound();
let toastTimer = null;
let modalKind = null;

// ------------------------- утилиты -------------------------
function other(s) { return s === 'w' ? 'b' : 'w'; }
function pad2(n) { return String(n).padStart(2, '0'); }
function nowStamp() {
  const d = new Date();
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
}
function fileStamp() { return nowStamp().replace(/[: ]/g, '-'); }
function fmtTime(sec) {
  const s = Math.max(0, Math.ceil(sec));
  return `${Math.floor(s / 60)}:${pad2(s % 60)}`;
}
function randomSeed() {
  const b = new Uint8Array(8);
  if (globalThis.crypto && crypto.getRandomValues) crypto.getRandomValues(b);
  else for (let i = 0; i < 8; i++) b[i] = Math.floor(Math.random() * 256);
  let v = 0n;
  for (let i = 7; i >= 0; i--) v = (v << 8n) | BigInt(b[i]);
  return v;
}
function seedParts(seed) {
  return [Number(seed & 0xffffffffn), Number((seed >> 32n) & 0xffffffffn)];
}
function T(s) {
  const lang = core ? core.lang() : 'ru';
  const ex = EXTRA[lang];
  if (ex && Object.prototype.hasOwnProperty.call(ex, s)) return ex[s];
  let v = trCache.get(s);
  if (v === undefined) {
    v = core ? core.tr(s) : s;
    trCache.set(s, v);
  }
  return v;
}
function setText(e, s) { if (e && e._txt !== s) { e._txt = s; e.textContent = s; } }
function setHTML(e, s) { if (e && e._html !== s) { e._html = s; e.innerHTML = s; } }
function setHidden(e, h) { if (e && e._hidden !== h) { e._hidden = h; e.hidden = h; } }
function setClass(e, c) { if (e && e._cls !== c) { e._cls = c; e.className = c; } }

function loadSettings() {
  try {
    const raw = document.cookie.split(';').map((x) => x.trim()).find((x) => x.startsWith(SETTINGS_COOKIE + '='));
    if (raw) {
      const obj = JSON.parse(decodeURIComponent(raw.slice(SETTINGS_COOKIE.length + 1)));
      if (obj && typeof obj === 'object') {
        settings = {
          ...DEFAULT_SETTINGS, ...obj,
          rules: { ...DEFAULT_RULES, ...(obj.rules || {}) },
        };
      }
    }
  } catch (_) {}
  if (!DIFFS.includes(settings.difficulty)) settings.difficulty = 'medium';
  if (!['hotseat', 'computer', 'network'].includes(settings.mode)) settings.mode = 'computer';
  if (!['w', 'b'].includes(settings.humanSide)) settings.humanSide = 'w';
  settings.soundVol = clampInt(settings.soundVol, 0, 100, 21);
  settings.musicVol = clampInt(settings.musicVol, 0, 100, 12);
  settings.sound = !!settings.sound;
  settings.music = !!settings.music;
  settings.hostBlack = !!settings.hostBlack;
  settings.chatInPause = settings.chatInPause !== false;
  settings.hints = settings.hints ? 1 : 0;
}
function clampInt(v, lo, hi, def) {
  const n = Number(v);
  if (!Number.isFinite(n)) return def;
  return Math.max(lo, Math.min(hi, Math.round(n)));
}
function saveSettings() {
  try {
    document.cookie = `${SETTINGS_COOKIE}=${encodeURIComponent(JSON.stringify(settings))}; max-age=31536000; path=/; SameSite=Lax`;
  } catch (_) {}
}

// ------------------------- язык -------------------------
function readCookie(name) {
  try {
    const raw = document.cookie.split(';').map((x) => x.trim()).find((x) => x.startsWith(name + '='));
    return raw ? decodeURIComponent(raw.slice(name.length + 1)) : '';
  } catch (_) { return ''; }
}
function savedLang() {
  let v = readCookie('shatmat.lang');
  if (!LANGS.includes(v)) {
    try { v = localStorage.getItem('shatmat.lang') || ''; } catch (_) { v = ''; }
  }
  return LANGS.includes(v) ? v : '';
}
async function applyGeoLang() {
  const country = await Net.fetchCountry(6000);
  if (!country || savedLang()) return false;
  const map = { RU: 'ru', ES: 'es', DE: 'de', FR: 'fr', TR: 'tr' };
  const lang = map[country] || 'en';
  if (core.lang() !== lang) core.set_lang(lang);
  trCache.clear();
  applyAllI18n();
  return true;
}
async function initLanguage() {
  const saved = savedLang();
  if (saved) {
    if (core.lang() !== saved) core.set_lang(saved);
    return;
  }
  if (await applyGeoLang()) return;
  // Релей мог не ответить с первого раза — одна повторная попытка.
  setTimeout(() => { if (!savedLang()) applyGeoLang(); }, 5000);
}
function setLang(code) {
  if (!LANGS.includes(code)) return;
  core.set_lang(code);
  trCache.clear();
  applyAllI18n();
  renderLobby();
}
function applyAllI18n() {
  document.querySelectorAll('[data-i18n]').forEach((e) => { e.textContent = T(e.dataset.i18n); });
  document.querySelectorAll('[data-i18n-ph]').forEach((e) => { e.placeholder = T(e.dataset.i18nPh); });
  document.documentElement.lang = core.lang();
  if (modalKind) closeModal();
  renderLobby();
  if (game.active) { game.lastMoveKey = ''; game.lastCapKey = ''; game.lastChatKey = ''; }
}

// ------------------------- выборки/снимок -------------------------
function snapshot() { return JSON.parse(core.state_json()); }
function currentSideList(snap) {
  // Кто «свой» в текущей партии (для подписи и сети).
  if (game.mode === 'hotseat') return null;
  if (game.mode === 'computer') return game.humanSide;
  if (game.mode === 'network') return game.mySide;
  return null;
}

// ------------------------- доска -------------------------
const squares = [];
const demoSquares = [];
function buildBoardInto(container, target) {
  if (!container) return;
  container.innerHTML = '';
  target.length = 0;
  const frag = document.createDocumentFragment();
  for (let row = 0; row < 8; row++) {
    const rank = 7 - row;
    for (let file = 0; file < 8; file++) {
      const sq = document.createElement('div');
      const light = (file + rank) % 2 !== 0;
      sq.className = 'sq ' + (light ? 'light' : 'dark');
      sq.dataset.f = String(file);
      sq.dataset.r = String(rank);
      sq.setAttribute('role', 'gridcell');
      const img = document.createElement('img');
      img.className = 'piece';
      img.alt = '';
      img.draggable = false;
      img.hidden = true;
      // Если SVG не загрузилась (сбой сети/сервера) — пара повторов с
      // паузой; без этого квадрат так и оставался бы «битой» картинкой.
      img.onerror = () => {
        const base = img._base;
        if (!base) return;
        const tries = img._tries || 0;
        if (tries >= 2) return;
        img._tries = tries + 1;
        setTimeout(() => {
          if (img._base === base) img.src = base + (base.includes('?') ? '&' : '?') + 'r=' + img._tries;
        }, 450 * img._tries);
      };
      const badge = document.createElement('span');
      badge.className = 'badge';
      badge.hidden = true;
      badge.textContent = '♛';
      // координаты, как в canvas: цифры — в левом столбце, буквы — в нижнем ряду.
      const cr = document.createElement('span');
      cr.className = 'coord r';
      cr.textContent = file === 0 ? String(rank + 1) : '';
      const cf = document.createElement('span');
      cf.className = 'coord f';
      cf.textContent = rank === 0 ? 'abcdefgh'[file] : '';
      sq.append(cr, cf, img, badge);
      sq._img = img; sq._badge = badge; sq._key = '';
      frag.appendChild(sq);
      target[file * 8 + rank] = sq;
    }
  }
  container.appendChild(frag);
}
function buildBoard() {
  buildBoardInto(el.board, squares);
  buildBoardInto(el.demoBoard, demoSquares);
}
const PIECE_SRC = {};
function pieceSrc(side, kind) {
  const k = side + kind;
  if (!PIECE_SRC[k]) PIECE_SRC[k] = `pieces/${side === 'w' ? 'white' : 'black'}_${KIND_FILE[kind]}.svg`;
  return PIECE_SRC[k];
}
function selectedOrLegal(snap) {
  const legalTo = new Map();
  if (snap.legal && snap.legal.length) {
    for (const m of snap.legal) {
      const k = m[2] * 8 + m[3];
      if (!legalTo.has(k) || m[4]) legalTo.set(k, m[4] ? 2 : 1);
    }
  }
  return legalTo;
}
function checkerSrc(side, kind, damka) {
  const s = side === 'w' ? 'white' : 'black';
  const k = KIND_FILE[kind] || 'pawn';
  // Король в шашечной фазе — с красным кольцом (без короны дамки).
  const crown = damka && kind !== 'k' ? '_damka' : '';
  return `pieces/checker_${s}_${k}${crown}.svg`;
}
function paintBoard(list, snap, interactive) {
  const legalTo = interactive ? selectedOrLegal(snap) : new Map();
  const lastSet = new Set();
  if (snap.lastMove) {
    lastSet.add(snap.lastMove[0] * 8 + snap.lastMove[1]);
    lastSet.add(snap.lastMove[2] * 8 + snap.lastMove[3]);
  }
  const capIdx = snap.lastCapture ? snap.lastCapture[0] * 8 + snap.lastCapture[1] : -1;
  const checkIdx = snap.checkSq ? snap.checkSq[0] * 8 + snap.checkSq[1] : -1;
  const peerIdx = interactive && game.mode === 'network' && game.net && game.net.active && game.peerPicked
    ? game.peerPicked[0] * 8 + game.peerPicked[1] : -1;
  // Смена природы: пока идёт переход (trans 0→1), фигуры «переворачиваются»
  // вокруг вертикальной оси, а на середине (t=0.5) картинка меняется на другую
  // форму (шахматы ↔ шашки) — как в canvas-версии.
  const flip = snap.trans > 0.0005 && snap.trans < 1 ? snap.trans : 0;
  const flipNew = flip >= 0.5;
  const formPhase = flip ? (flipNew ? (snap.phase === 'chess' ? 'checkers' : 'chess') : snap.phase) : snap.phase;
  const checkers = formPhase === 'checkers';
  for (let f = 0; f < 8; f++) {
    for (let r = 0; r < 8; r++) {
      const idx = f * 8 + r;
      const sq = list[idx];
      let cls = 'sq ' + (((f + r) % 2 !== 0) ? 'light' : 'dark');
      if (lastSet.has(idx)) cls += ' last';
      if (idx === capIdx) cls += ' cap';
      if (interactive && snap.selected && snap.selected[0] === f && snap.selected[1] === r) cls += ' sel';
      if (idx === checkIdx) cls += ' check';
      if (idx === peerIdx && idx !== capIdx) cls += ' peer';
      const lv = interactive ? legalTo.get(idx) : 0;
      if (lv) cls += lv === 2 ? ' legal legal-cap' : ' legal';
      const p = snap.board[idx];
      const key = cls + '|' + (p ? p.s + p.k + (p.damka ? 'D' : '') : '-') + '|' + (checkers ? 'c' : 'x');
      if (sq._key !== key) {
        sq._key = key;
        sq.className = cls;
        if (p) {
          const src = checkers ? checkerSrc(p.s, p.k, p.damka) : pieceSrc(p.s, p.k);
          if (sq._img._base !== src) {
            sq._img._base = src; sq._img._tries = 0;
            sq._img.src = src;
          }
          sq._img.hidden = false;
          // В шашечной фазе корона/кольцо уже нарисованы на самой шашке —
          // текстовый бейдж ♛ не нужен.
          sq._badge.hidden = !p.damka || checkers;
        } else {
          sq._img.hidden = true;
          sq._badge.hidden = true;
        }
      }
      // Масштаб по X каждый кадр перехода (ключ не меняется — ставим отдельно).
      if (sq._img) {
        if (p && flip) {
          sq._img.style.transform = `scaleX(${Math.max(0.03, Math.abs(Math.cos(Math.PI * flip))).toFixed(3)})`;
        } else if (sq._img.style.transform) {
          sq._img.style.transform = '';
        }
      }
    }
  }
  setClass(document.body, 'phase-' + snap.phase);
}
function renderBoard(snap) { paintBoard(squares, snap, true); }
function renderDemoBoard(snap) { paintBoard(demoSquares, snap, false); }

// ------------------------- анимации ходов (как в canvas) -------------------------
// Фигура «едет» из клетки в клетку ~0.5 с (canvas: MOVE_ANIM_SECS = 0.50),
// взятая — растворяется на своей клетке. Делаем DOM-призраками поверх доски:
// настоящая фигура на клетке назначения скрыта до конца перелёта.
function animateMove(list, boardEl, snap, rec) {
  if (!rec || !rec.from || !rec.to) return;
  const ff = rec.from[0], fr = rec.from[1], tf = rec.to[0], tr = rec.to[1];
  if (ff === tf && fr === tr) return;
  const br = boardEl.getBoundingClientRect();
  if (!br.width) return;
  const cell = br.width / 8;
  const size = cell * 0.84;
  const dest = list[tf * 8 + tr];
  // Вид фигуры берём из нового снимка: к моменту вызова paintBoard ещё не
  // перерисовал клетку назначения (там могла быть пустота или чужая фигура).
  const dp = snap.board[tf * 8 + tr];
  const src = dp ? (snap.phase === 'checkers' ? checkerSrc(dp.s, dp.k, dp.damka) : pieceSrc(dp.s, dp.k)) : null;
  if (src) {
    const g = document.createElement('img');
    g.className = 'anim-ghost';
    g.alt = ''; g.draggable = false;
    g.src = src;
    g.style.width = size + 'px';
    g.style.height = size + 'px';
    g.style.left = (ff * cell + cell * 0.08) + 'px';
    g.style.top = ((7 - fr) * cell + cell * 0.08) + 'px';
    boardEl.appendChild(g);
    dest._img.style.visibility = 'hidden';
    const dx = (tf - ff) * cell, dy = (fr - tr) * cell;
    // Фиксируем стартовое состояние (чтение offsetWidth запускает расчёт
    // стилей) и только потом ставим transition — иначе, если призрак создан
    // в том же кадре, transition не запускается и фигура «прыгает».
    void g.offsetWidth;
    g.style.transition = 'transform .5s cubic-bezier(.2, .72, .28, 1)';
    g.style.transform = `translate(${dx}px, ${dy}px)`;
    setTimeout(() => {
      g.remove();
      if (dest._img) dest._img.style.visibility = '';
    }, 560);
  }
  // Взятая фигура: призрак на клетке взятия плавно растворяется.
  const cap = snap.lastCapture;
  if (cap && rec.captured) {
    const p = rec.captured;
    const csrc = rec.phase === 'checkers' ? checkerSrc(p.s, p.k, false) : pieceSrc(p.s, p.k);
    const cg = document.createElement('img');
    cg.className = 'anim-cap';
    cg.alt = ''; cg.draggable = false;
    cg.src = csrc;
    cg.style.width = size + 'px';
    cg.style.height = size + 'px';
    cg.style.left = (cap[0] * cell + cell * 0.08) + 'px';
    cg.style.top = ((7 - cap[1]) * cell + cell * 0.08) + 'px';
    boardEl.appendChild(cg);
    void cg.offsetWidth; // см. комментарий к перелёту фигуры
    cg.style.opacity = '0';
    cg.style.transform = 'scale(.72)';
    setTimeout(() => cg.remove(), 520);
  }
}

// ------------------------- промоушен / оверлеи -------------------------
let promoKey = '';
function renderOverlays(snap) {
  // Превращение
  if (snap.pendingPromotion) {
    const side = snap.turn;
    const key = side + '|' + snap.promotionFree;
    setHidden(el.promo, false);
    if (promoKey !== key) {
      promoKey = key;
      const kinds = ['q', 'r', 'b', 'n'];
      el.promoPieces.innerHTML = kinds.map((k) =>
        `<button class="promo-btn" data-promo="${k}" type="button" aria-label="${k}"><img src="${pieceSrc(side, k)}" alt=""></button>`).join('');
    }
  } else {
    setHidden(el.promo, true);
    promoKey = '';
  }
  // Пауза
  const showPause = snap.paused && !snap.finished && !game.interrupted && !snap.pendingPromotion;
  setHidden(el.pauseVeil, !showPause);
  if (showPause) {
    const txt = game.mode === 'network'
      ? T('Партия на паузе — нажмите «Продолжить»')
      : T('Нажмите «Продолжить» или пробел');
    setText(el.pauseSub, txt);
  }
  // Сумерки
  const trans = snap.trans || 0;
  const showTw = trans > 0.0005 && trans < 1 && !snap.finished;
  setHidden(el.twilightVeil, !showTw);
  if (showTw) {
    const a = Math.sin(Math.min(1, Math.max(0, trans)) * Math.PI);
    el.twilightVeil.style.opacity = String(Math.max(0.15, Math.min(1, a * 1.1)));
    setText(el.twilightText, T('Сумерки'));
  }
  // Доска выключена, пока идёт превращение/пауза
  setHidden(el.promo, !snap.pendingPromotion);
}

// ------------------------- сайдбар -------------------------
function modeLabel() {
  if (game.mode === 'hotseat') return T('вдвоём');
  if (game.mode === 'network') return T('по сети');
  const side = T(game.aiSide === 'w' ? 'белые' : 'чёрные');
  return `${T('с компьютером')} (${T(DIFF_LABEL[game.difficulty] || 'средне')}) · ${T('компьютер')}: ${side}`;
}
function diffLabel() { return DIFF_LABEL[game.difficulty] || 'средне'; }
function movesHtml(hist) {
  return hist.map((r, i) => {
    const n = Math.floor(i / 2) + 1;
    const num = i % 2 === 0 ? `${n}.` : `${n}…`;
    const cap = r.captured ? '<span class="cap">×</span>' : '';
    const promo = r.promo ? `=${String(r.promo).toUpperCase()}` : '';
    return `<div class="mv"><b>${num}</b><span>${r.fromName}–${r.toName}${cap}${promo}</span>`
      + `<span class="ph">${T(PHASE_FILE_LABEL[r.phase] || r.phase)}</span></div>`;
  }).join('');
}
function clockParts(snap, over) {
  const byMoves = snap.nature === 'hybrid' && snap.twilightByMoves;
  const useMove = byMoves || snap.moveTimer;
  const val = useMove ? snap.moveLeft : (snap.phaseLeft != null ? snap.phaseLeft : snap.phaseTotal);
  let sub = '';
  if (!over) {
    if (snap.paused) sub = T('пауза');
    else if (byMoves) sub = snap.hideSwitchHint ? '' : T('смена через {n} х.').replace('{n}', String(snap.switchIn));
    else if (snap.nature === 'hybrid') sub = snap.autoPhase ? T('автосмена') : T('смена по времени');
    else sub = snap.moveTimer ? T('время хода') : T('без таймера');
  }
  let ratio = 1;
  if (byMoves) {
    const len = Math.max(1, snap.phase === 'chess' ? snap.chessMoves : snap.checkersMoves);
    const total = Math.max(1, 2 * len - (snap.starterEnds ? 1 : 0));
    ratio = Math.max(0, Math.min(1, (total - snap.pliesInPhase) / total));
  } else if (useMove) {
    ratio = snap.moveLimit ? Math.max(0, Math.min(1, snap.moveLeft / snap.moveLimit)) : 1;
  } else {
    ratio = snap.phaseTotal ? Math.max(0, Math.min(1, snap.phaseLeft / snap.phaseTotal)) : 1;
  }
  return { val, sub, ratio, useMove };
}

function renderSide(snap) {
  const finished = !!snap.finished;
  const over = finished || !!game.interrupted;
  const netActive = game.mode === 'network' && game.net && game.net.active;

  setText(el.phaseBadge, T(snap.phase === 'chess' ? 'ШАХМАТЫ' : 'ШАШКИ'));

  // Часы и полоса
  const ck = clockParts(snap, over);
  setText(el.phaseClock, fmtTime(ck.val));
  el.phaseClock.classList.toggle('low', !over && ck.val <= 10 && (ck.useMove || snap.nature === 'hybrid'));
  setText(el.phaseSub, ck.sub);
  el.phaseBar.style.width = (ck.ratio * 100).toFixed(1) + '%';

  // Ход
  const thinking = game.mode === 'computer' && snap.turn === game.aiSide && !over && !snap.paused;
  let status = '';
  if (over) status = finished ? T('Партия окончена') : '';
  else if (snap.paused) status = T('пауза');
  else if (thinking) status = T('Компьютер думает…');
  else if (game.mode === 'network' && netActive) status = snap.turn === game.mySide ? T('ваш ход') : T('ход соперника');
  else if (game.mode === 'computer' && snap.turn === game.humanSide) status = T('ваш ход');
  setText(el.sideStatus, status);
  setClass(el.turnDot, 'dot ' + (snap.turn === 'w' ? 'w' : 'b'));
  let turnText = '';
  if (!over) {
    turnText = T(snap.turn === 'w' ? 'Ход белых' : 'Ход чёрных');
    if (snap.inCheck) turnText += ' · ' + T('Шах!');
  }
  setText(el.turnText, turnText);

  // Игроки
  let players = '';
  if (game.mode === 'hotseat') players = T('вдвоём');
  else if (game.mode === 'computer') {
    players = (game.humanSide === 'w' ? T('вы играете белыми') : T('вы играете чёрными'))
      + ' · ' + T('с компьютером') + ' (' + T(diffLabel()) + ')';
  } else if (game.mode === 'network') {
    players = game.mySide ? (game.mySide === 'w' ? T('вы играете белыми') : T('вы играете чёрными')) : '';
    if (game.net && game.net.peerId) {
      players += ' · ' + T('Соперник {id}').replace('{id}', Net.displayId(game.net.peerId));
    }
  }
  setText(el.playersLine, players);

  // Итог
  let resultText = '';
  if (game.interrupted) resultText = game.interrupted;
  else if (finished) {
    const st = snap.status || {};
    if (st.kind === 'win') {
      const title = T(st.side === 'w' ? 'Победа белых' : 'Победа чёрных');
      let reason = st.reason ? T(st.reason) : '';
      // В сети причина «соперник сдался» приходит обеим сторонам: тому,
      // кто сдался, показываем «вы сдались» (как в статусе сети).
      if (st.reason === 'соперник сдался' && game.mode === 'network' && game.mySide && st.side && other(st.side) === game.mySide) {
        reason = T('Вы сдались');
        reason = reason.charAt(0).toLowerCase() + reason.slice(1);
      }
      resultText = reason ? title + ' — ' + reason : title;
    } else if (st.kind === 'draw') {
      const reason = st.reason ? T(st.reason) : '';
      resultText = T('Ничья') + (reason ? ' — ' + reason : '');
    }
  }
  setHidden(el.resultLine, !resultText);
  setText(el.resultLine, resultText);

  // Ходы
  const hist = snap.history || [];
  const lastRec = hist[hist.length - 1];
  const moveKey = hist.length + '|' + core.lang() + '|' + (lastRec ? (lastRec.promo || '') : '');
  if (moveKey !== game.lastMoveKey) {
    game.lastMoveKey = moveKey;
    if (!hist.length) {
      el.moves.innerHTML = `<div class="mv-empty">${T('пока тихо — сделайте первый ход')}</div>`;
    } else {
      el.moves.innerHTML = movesHtml(hist);
      el.moves.scrollTop = el.moves.scrollHeight;
    }
  }

  // Срубленные
  const cap = snap.captured || { byWhite: [], byBlack: [] };
  const capKey = cap.byWhite.length + '|' + cap.byBlack.length + '|' + core.lang();
  if (capKey !== game.lastCapKey) {
    game.lastCapKey = capKey;
    const capHtml = (arr, side) => arr.map((p) =>
      `<img src="${pieceSrc(side, p.k)}" alt="">${p.damka ? '<span class="badge-inline">♛</span>' : ''}`).join('');
    el.capW.innerHTML = capHtml(cap.byWhite, 'b');
    el.capB.innerHTML = capHtml(cap.byBlack, 'w');
  }
  setText(el.capWLabel, `${T('срублено')} · ${T('белые')}`);
  setText(el.capBLabel, `${T('срублено')} · ${T('чёрные')}`);

  // Примечания
  if (snap.notes && snap.notes.length) {
    setHidden(el.notes, false);
    setHTML(el.notes, snap.notes.slice(-2).map((n) => `<div>${n.text}</div>`).join(''));
  } else {
    setHidden(el.notes, true);
  }

  // Сетевая панель
  setHidden(el.netPanel, !(game.mode === 'network' && game.net));
  if (game.mode === 'network' && game.net) {
    setText(el.netRoomLabel, game.net.room ? T('комната {code}').replace('{code}', game.net.room) : '');
    setText(el.netStatusLine, game.net.statusText || '');
    el.netStatusLine.classList.toggle('err', !!game.net.error);
  }

  // Кнопки
  const netLive = netActive && !over;
  setHidden(el.pauseBtn, over || (game.mode === 'network' && !netActive));
  setText(el.pauseBtn, snap.paused ? T('Продолжить') : T('Пауза'));
  setHidden(el.drawBtn, !(netLive) || game.drawOffer || game.drawPending);
  setHidden(el.acceptDrawBtn, !(netLive && game.drawOffer));
  setHidden(el.declineDrawBtn, !(netLive && game.drawOffer));
  setHidden(el.resignBtn, !netLive);
  const canProposeRematch = netActive && finished && !game.rematchOffer && !game.rematchPending;
  setHidden(el.rematchBtn, !canProposeRematch);
  setHidden(el.acceptRematchBtn, !(netActive && finished && game.rematchOffer));
  setHidden(el.declineRematchBtn, !(netActive && finished && game.rematchOffer));
  // «Поменяться цветами» — как чип в desktop-версии: доступен, пока
  // предложение реванша не отправлено и не принято.
  setHidden(el.swapBtn, !canProposeRematch);
  el.swapBtn.classList.toggle('on', !!game.rematchSwap);
  el.swapBtn.setAttribute('aria-pressed', game.rematchSwap ? 'true' : 'false');
  setHidden(el.newBtn, game.mode === 'network' || !over);
  setHidden(el.menuBtn, false);
}

function renderDemoSide(snap) {
  setText(el.demoPhase, T(snap.phase === 'chess' ? 'ШАХМАТЫ' : 'ШАШКИ'));
  const ck = clockParts(snap, !!snap.finished);
  setText(el.demoClock, fmtTime(ck.val));
  el.demoClock.classList.toggle('low', !snap.finished && ck.val <= 10 && (ck.useMove || snap.nature === 'hybrid'));
  setText(el.demoSub, ck.sub);
  el.demoBar.style.width = (ck.ratio * 100).toFixed(1) + '%';
  setClass(el.demoDot, 'dot ' + (snap.turn === 'w' ? 'w' : 'b'));
  setText(el.demoTurn, snap.finished ? T('Партия окончена') : T(snap.turn === 'w' ? 'Ход белых' : 'Ход чёрных'));
  // Журнал демо-партии: как в canvas — пока ходов нет, подсказка и совет;
  // дальше — список ходов (это демо, не ваша партия).
  const hist = snap.history || [];
  const key = hist.length + '|' + core.lang();
  if (demo.movesKey !== key) {
    demo.movesKey = key;
    if (!hist.length) {
      el.demoMoves.innerHTML = `<div class="mv-empty">${T('Демонстрация: компьютер играет сам с собой')}</div>`;
    } else {
      el.demoMoves.innerHTML = movesHtml(hist);
      el.demoMoves.scrollTop = el.demoMoves.scrollHeight;
    }
  }
  setHidden(el.demoTip, hist.length > 0);
}

function renderChat() {
  const key = game.chat.map((m) => (m.mine ? '1' : '0') + m.text).join('\u0001');
  if (key === game.lastChatKey) return;
  game.lastChatKey = key;
  el.chatLog.innerHTML = game.chat.map((m) =>
    `<div class="chat-msg ${m.mine ? 'mine' : 'theirs'}"><span class="who">${m.mine ? T('вы') : T('соперник')}</span>${escapeHtml(m.text)}</div>`).join('');
  el.chatLog.scrollTop = el.chatLog.scrollHeight;
}
function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}
function appendChat(mine, text) {
  const t = String(text || '').trim();
  if (!t) return;
  game.chat.push({ mine, text: t });
  if (game.chat.length > 100) game.chat.shift();
  renderChat();
}

// ------------------------- лобби -------------------------
function showScreen(which) {
  setHidden(el.lobby, which !== 'lobby');
  setHidden(el.game, which !== 'game');
  setHidden(el.topDemo, which !== 'lobby');
}
function updateLobbyNetStatus() {
  const net = game.net;
  let txt = '', err = false;
  if (net) { txt = net.statusText || ''; err = !!net.error; }
  setText(el.lobbyNetStatus, txt);
  el.lobbyNetStatus.classList.toggle('err', err);
}
function renderLobby() {
  // чипы
  el.modeChips.querySelectorAll('.chip').forEach((b) => b.classList.toggle('on', b.dataset.mode === settings.mode));
  el.difficultyChips.querySelectorAll('.chip').forEach((b) => b.classList.toggle('on', b.dataset.diff === settings.difficulty));
  el.sideChips.querySelectorAll('.chip').forEach((b) => b.classList.toggle('on', b.dataset.side === settings.humanSide));
  setHidden(el.difficultyRow, settings.mode !== 'computer');
  setHidden(el.sideRow, settings.mode !== 'computer');
  setHidden(el.playBtn, settings.mode === 'network');
  el.playBtn.disabled = false;
  // правила (свёрнутая карточка «показать/скрыть», как в canvas)
  try {
    setText(el.rulesSummary, core.rules_summary());
    setText(el.rulesCode, core.rules_code());
  } catch (_) {}
  setHidden(el.rulesBody, !rulesOpen);
  setText(el.rulesToggle, T(rulesOpen ? 'скрыть' : 'показать'));
  // сеть в лобби
  setHidden(el.netLobby, settings.mode !== 'network');
  if (settings.mode === 'network') renderLobbyNet();
  updateLobbyNetStatus();
  // «Первые шаги» — один раз, поверх демо-доски (как в canvas-версии).
  setHidden(el.hints, !(!settings.hints && !game.active));
  // адаптив: подсказка про сторону
  if (game.active) return;
}
function dismissHints() {
  if (settings.hints) return;
  settings.hints = 1;
  saveSettings();
  if (el.hints) setHidden(el.hints, true);
}
function lobbyNetPhase() {
  const net = game.net;
  if (!net) return 'idle';
  if (net.phase === 'failed' || net.phase === 'closed') return 'idle';
  return net.phase; // connecting | host | join | lobby
}
function renderLobbyNet() {
  const net = game.net;
  const phase = lobbyNetPhase();
  const active = !!net && phase !== 'idle';
  setHidden(el.netLobbyIdle, active);
  setHidden(el.netLobbyRoom, !active);
  if (active) {
    setText(el.lobbyRoomCode, net.room || '');
    setText(el.lobbyInviteLink, net.room ? Net.inviteLink(net.room) : '');
    setHidden(el.cancelRoomBtn, false);
    setText(el.cancelRoomBtn, net.role === 'host' || net.host ? T('Отменить ожидание') : T('Отменить'));
    const inviteBlock = el.lobbyInviteLink.closest('.invite-line');
    setHidden(inviteBlock, !(net.role === 'host' || net.host));
    const invLabel = el.lobbyInviteLink.previousElementSibling && el.lobbyInviteLink.previousElementSibling.classList.contains('label')
      ? el.lobbyInviteLink.previousElementSibling : null;
    if (invLabel) setHidden(invLabel, !(net.role === 'host' || net.host));
  }
  updateLobbyNetStatus();
}

// ------------------------- игра: запуск/конец -------------------------
function showGame() { showScreen('game'); }
function startLocalGame() {
  sound.unlock();
  dismissHints();
  stopDemo();
  const seed = randomSeed();
  core.set_rules(settings.rules);
  const [lo, hi] = seedParts(seed);
  core.start_game(lo, hi);
  game.active = true;
  game.mode = settings.mode === 'computer' ? 'computer' : 'hotseat';
  game.humanSide = settings.humanSide;
  game.aiSide = game.mode === 'computer' ? other(settings.humanSide) : null;
  game.mySide = null;
  game.difficulty = settings.difficulty;
  game.startedAt = nowStamp();
  game.logMode = modeLabel();
  game.logWritten = false; game.lastLog = null; game.interrupted = '';
  game.snap = null; game.prevPhase = null;
  game.aiGen++; game.aiWanted = false; game.aiResult = null;
  game.localMove = null;
  game.drawOffer = false; game.drawPending = false;
  game.rematchOffer = null; game.rematchPending = false;
  game.peerPicked = null; game.lastPicked = null;
  game.lastMoveKey = ''; game.lastCapKey = '';
  game.phaseClass = '';
  showGame();
  refresh();
}
function startNetworkGame(seed, { mySide, hostBlack, mode = 'network' }) {
  dismissHints();
  stopDemo();
  core.start_game(...seedParts(seed));
  game.active = true;
  game.mode = mode;
  game.mySide = mySide;
  game.humanSide = mySide;
  game.aiSide = null;
  game.net.hostBlack = !!hostBlack;
  game.net.mySide = mySide;
  game.startedAt = nowStamp();
  game.logMode = modeLabel();
  game.logWritten = false; game.lastLog = null; game.interrupted = '';
  game.snap = null; game.prevPhase = null;
  game.aiGen++; game.aiWanted = false; game.aiResult = null;
  game.localMove = null;
  game.drawOffer = false; game.drawPending = false;
  game.rematchOffer = null; game.rematchPending = false; game.rematchSwap = false;
  game.peerPicked = null; game.lastPicked = null;
  game.lastMoveKey = ''; game.lastCapKey = '';
  game.phaseClass = '';
  showGame();
  refresh();
}
function finalizeLog(interrupted) {
  if (!game.active || game.logWritten) return;
  try {
    const text = core.log_text(game.startedAt || '—', game.logMode || '', interrupted || '');
    game.lastLog = { name: `game-${fileStamp()}.txt`, text };
    game.logWritten = true;
  } catch (_) { game.logWritten = true; }
}
function downloadLog() {
  if (!core) return;
  let text = game.lastLog && game.lastLog.text;
  let name = game.lastLog && game.lastLog.name;
  if (!text) {
    try {
      text = core.log_text(game.startedAt || '—', game.logMode || modeLabel(), game.interrupted || '');
    } catch (_) { text = ''; }
  }
  if (!name) name = `game-${fileStamp()}.txt`;
  if (!text) { showToast(T('Лог пуст')); return; }
  try {
    const blob = new Blob([text], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url; a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 4000);
    showToast(T('Лог скачан'));
  } catch (_) {}
}
function goMenu() {
  if (game.active) {
    if (game.mode === 'network' && game.net) {
      netSendBye(T('закрыт вами'));
      closeRelay();
    }
    if (!game.logWritten && !game.interrupted) {
      const why = T('прервана');
      game.interrupted = why;
      finalizeLog(why);
    }
  }
  clearNetTimers();
  game.active = false;
  game.mode = settings.mode === 'network' ? 'network' : settings.mode;
  game.net = null;
  game.snap = null;
  game.chat = [];
  game.lastChatKey = '';
  el.chatLog.innerHTML = '';
  showScreen('lobby');
  renderLobby();
  renderLobbyNet();
  startDemo();
}

// ------------------------- ИИ -------------------------
let aiWorker = null;
const aiPending = new Map();
let aiSeq = 0;
function ensureAI() {
  if (aiWorker) return aiWorker;
  try {
    aiWorker = new Worker(new URL('../ai_worker.js', import.meta.url), { type: 'module' });
    aiWorker.onmessage = (ev) => {
      const d = ev.data;
      if (!Array.isArray(d)) return;
      const p = aiPending.get(d[0]);
      if (!p) return;
      aiPending.delete(d[0]);
      if (d.length >= 9) {
        p.resolve({ from: [d[1], d[2]], to: [d[3], d[4]], captured: d[5] >= 0 ? [d[5], d[6]] : null });
      } else {
        p.resolve(null);
      }
    };
    aiWorker.onerror = () => {
      for (const p of aiPending.values()) p.resolve(null);
      aiPending.clear();
    };
  } catch (_) {
    aiWorker = null;
  }
  return aiWorker;
}
function requestAI(stateBytes, diffIdx, seed, budgetMs) {
  return new Promise((resolve) => {
    const w = ensureAI();
    if (!w) { resolve(null); return; }
    const id = ++aiSeq;
    aiPending.set(id, { resolve });
    const [lo, hi] = seedParts(seed || randomSeed());
    const budget = budgetMs != null ? budgetMs : (AI_BUDGET[game.difficulty] ?? 750);
    try {
      w.postMessage([id, diffIdx, lo, hi, budget, Array.from(stateBytes)]);
    } catch (_) {
      aiPending.delete(id);
      resolve(null);
    }
    setTimeout(() => {
      if (aiPending.has(id)) {
        aiPending.delete(id);
        resolve(null);
      }
    }, 15000);
  });
}
function aiStep() {
  if (!game.active || game.mode !== 'computer' || !game.snap) return;
  const snap = game.snap;
  const myTurnAI = snap.turn === game.aiSide && !snap.finished && !snap.paused && !snap.pendingPromotion
    && !snap.locked && snap.trans === 0 && !game.interrupted;
  if (!myTurnAI) return;
  if (!game.aiWanted && !game.aiResult) {
    game.aiWanted = true;
    const gen = ++game.aiGen;
    game.aiStart = performance.now();
    const st = core.export_state();
    const diffIdx = DIFF_IDX[game.difficulty] ?? 1;
    requestAI(st, diffIdx, randomSeed()).then((res) => {
      if (gen === game.aiGen) game.aiResult = res || { fallback: true };
    });
  }
  if (game.aiResult && performance.now() - game.aiStart >= 420) {
    const res = game.aiResult;
    game.aiResult = null;
    game.aiWanted = false;
    applyAiResult(res);
  }
}
function applyAiResult(res) {
  if (!game.active) return;
  let ok = false;
  if (res && res.from && res.to) {
    ok = core.force_move(res.from[0], res.from[1], res.to[0], res.to[1], '');
  }
  if (!ok) {
    const seed = randomSeed();
    core.auto_move(...seedParts(seed));
  }
  refresh();
}

// ------------------------- аттракт-режим в лобби -------------------------
// Демо-партия ИИ–ИИ на отдельном ядре: стартовая страница сразу показывает
// игровое поле (как canvas-версия), а чипы в сайдбаре настраивают вашу партию.
const DEMO_DIFF = 1; // «средне»
const DEMO_BUDGET = 450;
function startDemo() {
  if (!demoCore || game.active) return;
  try {
    demoCore.set_rules(settings.rules);
    demoCore.start_game(...seedParts(randomSeed()));
  } catch (_) { demo.active = false; return; }
  demo.active = true;
  demo.wanted = false; demo.result = null; demo.gen++; demo.start = 0;
  demo.snap = null; demo.finishedAt = 0; demo.movesKey = '';
  refreshDemo();
}
function stopDemo() {
  demo.active = false; demo.gen++; demo.wanted = false; demo.result = null;
  demo.snap = null; demo.finishedAt = 0;
}
function refreshDemo() {
  if (!demoCore || !demo.active) return;
  let snap;
  try { snap = JSON.parse(demoCore.state_json()); } catch (_) { return; }
  demo.snap = snap;
  renderDemoBoard(snap);
  renderDemoSide(snap);
}
function demoLoop(dt) {
  if (!demoCore || game.active || !el.lobby || el.lobby.hidden) return;
  if (!demo.active) { startDemo(); return; }
  try { demoCore.tick(dt); } catch (_) {}
  let snap;
  try { snap = JSON.parse(demoCore.state_json()); } catch (_) { return; }
  demo.snap = snap;
  renderDemoBoard(snap);
  renderDemoSide(snap);
  if (snap.finished) {
    // Итог показываем пару секунд — потом начинаем новую демо-партию.
    if (!demo.finishedAt) demo.finishedAt = performance.now();
    if (performance.now() - demo.finishedAt > 2600) startDemo();
    return;
  }
  demo.finishedAt = 0;
  if (snap.paused || snap.locked || snap.trans > 0) return;
  // Свободный выбор фигуры после смены фаз (если случится в демо) — ферзь.
  if (snap.pendingPromotion) {
    if (snap.promotionFree) {
      try { demoCore.choose_promotion('q'); } catch (_) {}
      refreshDemo();
    }
    return;
  }
  // Ход делает «компьютер» через тот же Web Worker, что и в партии с ИИ.
  if (demo.wanted) {
    if (demo.result && performance.now() - demo.start >= 550) {
      demo.wanted = false;
      const res = demo.result;
      demo.result = null;
      let ok = false;
      if (res && res.from && res.to) ok = demoCore.force_move(res.from[0], res.from[1], res.to[0], res.to[1], '');
      if (!ok) demoCore.auto_move(...seedParts(randomSeed()));
      const ns = JSON.parse(demoCore.state_json());
      if (ns.history.length > snap.history.length) {
        animateMove(demoSquares, el.demoBoard, ns, ns.history[ns.history.length - 1]);
      }
      demo.snap = ns;
      renderDemoBoard(ns);
      renderDemoSide(ns);
    }
    return;
  }
  demo.wanted = true;
  demo.start = performance.now();
  demo.result = null;
  const gen = ++demo.gen;
  let st;
  try { st = demoCore.export_state(); } catch (_) { demo.wanted = false; return; }
  requestAI(st, DEMO_DIFF, randomSeed(), DEMO_BUDGET).then((res) => {
    if (gen === demo.gen) demo.result = res || { fallback: true };
  });
}

// ------------------------- сеть: отправка -------------------------
function netFlags() {
  let f = 0;
  if (settings.chatInPause) f |= 1;
  if (settings.hostBlack) f |= 2;
  if (settings.rules.promotionEndsChain) f |= 4;
  return f;
}
function netSend(bytes) {
  if (game.net && game.net.relay) game.net.relay.sendMsg(bytes);
}
function netSendBye(reason) {
  if (game.net && game.net.relay && game.net.active) netSend(Net.encode.bye(reason));
}
function closeRelay() {
  clearNetTimers();
  if (game.net && game.net.relay) game.net.relay.close();
  if (game.net) { game.net.active = false; game.net.phase = 'closed'; game.net.connected = false; }
}
function clearNetTimers() {
  if (game.net) {
    if (game.net.retryTimer) { clearTimeout(game.net.retryTimer); game.net.retryTimer = null; }
    if (game.net.waitTimer) { clearTimeout(game.net.waitTimer); game.net.waitTimer = null; }
  }
}
function scheduleReconnect() {
  const net = game.net;
  if (!net) return;
  clearNetTimers();
  net.retryTimer = setTimeout(() => {
    net.retryTimer = null;
    if (game.net !== net) return;
    net.relay.reconnect();
  }, 3000);
  net.waitTimer = setTimeout(() => {
    net.waitTimer = null;
    if (game.net !== net) return;
    if (net.phase === 'closed' || net.phase === 'failed') return;
    const why = T('Соперник не вернулся — партия завершена');
    net.statusText = why; net.error = true;
    finishNetAbandon(why);
  }, 25000);
}
function finishNetAbandon(reasonText) {
  clearNetTimers();
  const net = game.net;
  if (net) {
    net.resume = false; net.active = false; net.phase = 'closed'; net.connected = false;
    if (net.relay) net.relay.close();
    net.statusText = reasonText; net.error = true;
  }
  if (game.active) {
    core.set_paused(true);
    game.interrupted = reasonText;
    finalizeLog(reasonText);
  }
  game.drawOffer = false; game.drawPending = false; game.rematchOffer = null;
  renderLobbyNet();
  if (game.active) renderSide(game.snap || snapshot());
}

// ------------------------- сеть: подключение -------------------------
function bindRelay(room, host) {
  const net = game.net;
  const relay = new Net.Relay({
    getHello: () => Net.encodeGreeting(Net.loadId(), core.rule_bytes(), settings.greet || '', netFlags()),
    onWelcome: (role, peer, roomName) => {
      if (game.net !== net) return;
      net.role = role; net.room = roomName || room; net.connected = true; net.error = false;
      if (net.resume) {
        net.statusText = role === 'host' ? T('Ждём соперника…') : T('Подключение…');
        net.phase = role === 'host' ? 'host' : 'join';
      } else {
        net.phase = role === 'host' ? 'host' : 'join';
        net.statusText = role === 'host'
          ? (peer ? '' : T('Ждём соперника…'))
          : (peer ? T('Подключение…') : T('Ждём хоста…'));
      }
      renderLobby(); renderLobbyNet();
    },
    onReady: () => { /* hello отправит Relay */ },
    onHello: (bytes) => onPeerHello(bytes),
    onMessage: (bytes) => onNetMessage(bytes),
    onPeerLeft: () => onNetPeerLost(),
    onDisconnected: () => onNetDisconnected(),
    onFull: () => {
      if (game.net !== net) return;
      net.statusText = T('Комната занята — попросите новый код'); net.error = true;
      net.phase = 'failed'; net.connected = false;
      if (net.relay) net.relay.close();
      renderLobby(); renderLobbyNet();
    },
    onFailed: () => {
      if (game.net !== net) return;
      if (game.active && net.active && net.resume) {
        net.retryTimer = setTimeout(() => {
          net.retryTimer = null;
          if (game.net !== net) return;
          net.relay.reconnect();
        }, 3000);
        return;
      }
      if (net.resume && game.active) {
        // соединение не восстановилось, ждём таймаут
        return;
      }
      net.statusText = T('Не удалось подключиться к серверу игры'); net.error = true;
      net.phase = 'failed'; net.connected = false;
      renderLobby(); renderLobbyNet();
      if (game.active) renderSide(game.snap || snapshot());
    },
  });
  net.relay = relay;
  relay.connect(room, { fresh: true });
}
function createRoom() {
  sound.unlock();
  dismissHints();
  closeRelay();
  const room = Net.randomCode(6);
  game.net = {
    relay: null, room, id: Net.loadId(), role: null, host: true, hostBlack: settings.hostBlack,
    active: false, resume: false, connected: false, phase: 'connecting', error: false,
    statusText: T('Создание комнаты…'), peerId: '', peerText: '', peerSettings: 0,
    retryTimer: null, waitTimer: null,
  };
  bindRelay(room, true);
  renderLobby(); renderLobbyNet();
}
function joinRoom(raw) {
  const code = Net.normalizeCode(raw);
  if (!code) { showToast(T('Неверный код комнаты')); return; }
  sound.unlock();
  dismissHints();
  closeRelay();
  game.net = {
    relay: null, room: code, id: Net.loadId(), role: null, host: false, hostBlack: false,
    active: false, resume: false, connected: false, phase: 'connecting', error: false,
    statusText: T('Подключение к комнате {code}…').replace('{code}', code), peerId: '', peerText: '', peerSettings: 0,
    retryTimer: null, waitTimer: null,
  };
  bindRelay(code, false);
  renderLobby(); renderLobbyNet();
}
function cancelNet() {
  netSendBye(T('закрыт вами'));
  closeRelay();
  clearNetTimers();
  game.net = null;
  renderLobby(); renderLobbyNet();
}

// ------------------------- сеть: входящие -------------------------
function onPeerHello(bytes) {
  const net = game.net;
  if (!net) return;
  const g = Net.decodeGreeting(bytes);
  if (!g) return;
  net.peerId = g.id; net.peerText = g.text; net.peerSettings = g.settings;
  if (net.resume) {
    // Соперник вернулся после обрыва.
    clearNetTimers();
    net.connected = true; net.error = false;
    if (net.role === 'host') {
      net.resume = false;
      net.relay.sendMsg(Net.encode.sync(core.export_state()));
      core.set_paused(false);
      net.statusText = T('Соперник вернулся — партия продолжается');
    } else {
      net.statusText = T('Соперник вернулся…');
    }
    if (game.active) { refresh(); renderSide(game.snap || snapshot()); } else { renderLobbyNet(); }
    return;
  }
  if (game.active) return;
  if (net.role === 'host') {
    // Хост: правила свои, назначает seed и начинает партию.
    core.set_rules(settings.rules);
    const seed = randomSeed();
    net.relay.sendMsg(Net.encode.seed(seed));
    net.active = true;
    net.phase = 'lobby';
    net.statusText = T('Партия началась');
    const hostBlack = !!settings.hostBlack;
    const mySide = hostBlack ? 'b' : 'w';
    net.hostBlack = hostBlack; net.mySide = mySide;
    if (net.peerText && net.peerText.trim()) appendChat(false, net.peerText);
    startNetworkGame(seed, { mySide, hostBlack });
  } else {
    // Гость: правила и сторону хоста получает из приветствия, ждёт Seed.
    core.apply_rule_bytes(g.rules);
    net.hostBlack = (g.settings & 2) !== 0;
    net.mySide = net.hostBlack ? 'w' : 'b';
    net.statusText = T('Партия начинается…');
    if (net.peerText && net.peerText.trim()) appendChat(false, net.peerText);
    // В лобби показываем правила хоста (их только что применили), иначе
    // карточка «Правила партии» оставалась бы со старым кодом.
    renderLobby();
  }
}
function onNetMessage(bytes) {
  const net = game.net;
  if (!net) return;
  const m = Net.decodeMessage(bytes);
  if (!m) return;
  switch (m.type) {
    case 'seed': {
      if (net.role !== 'joiner') break;
      net.active = true;
      net.phase = 'lobby';
      net.statusText = T('Партия началась');
      const mySide = net.mySide || (net.hostBlack ? 'w' : 'b');
      startNetworkGame(m.seed, { mySide, hostBlack: net.hostBlack });
      break;
    }
    case 'move': {
      const ok = core.force_move(m.from[0], m.from[1], m.to[0], m.to[1], m.promo || '');
      if (!ok) {
        net.statusText = T('Позиции разошлись — партия остановлена'); net.error = true;
        core.set_paused(true);
      }
      refresh();
      break;
    }
    case 'hash': {
      let mine = '';
      try { mine = core.position_hash(); } catch (_) {}
      if (mine && mine !== m.hash.toString()) {
        net.statusText = T('Позиции разошлись — партия остановлена'); net.error = true;
        core.set_paused(true);
        refresh();
      }
      break;
    }
    case 'pause': {
      core.set_paused(!!m.on);
      net.statusText = m.on ? T('Соперник поставил паузу') : T('Соперник снял паузу');
      refresh();
      break;
    }
    case 'chat': appendChat(false, m.text); break;
    case 'bye': {
      const why = T('Соперник вышел из игры');
      net.statusText = why; net.error = true;
      finishNetAbandon(why);
      break;
    }
    case 'sync': {
      if (core.import_state(m.data)) {
        net.resume = false;
        core.set_paused(false);
        net.statusText = T('Соперник вернулся — партия продолжается');
        clearNetTimers();
        refresh();
      } else {
        net.statusText = T('Не удалось продолжить партию'); net.error = true;
      }
      break;
    }
    case 'resign': {
      if (game.active && !game.snap?.finished) {
        const loser = game.mySide ? other(game.mySide) : game.snap?.turn;
        core.resign(loser || 'w');
        net.statusText = T('Соперник сдался');
        refresh();
      }
      break;
    }
    case 'draw_offer': {
      if (game.drawPending) {
        game.drawPending = false;
        core.agree_draw();
        netSend(Net.encode.drawAccept());
      } else {
        game.drawOffer = true;
        net.statusText = T('Соперник предлагает ничью');
      }
      refresh();
      break;
    }
    case 'draw_accept': {
      if (game.drawPending) {
        game.drawPending = false; game.drawOffer = false;
        core.agree_draw();
        net.statusText = T('Ничья по согласию');
        refresh();
      }
      break;
    }
    case 'draw_decline': {
      game.drawPending = false;
      net.statusText = T('Соперник отклонил ничью');
      renderSide(game.snap || snapshot());
      break;
    }
    case 'rematch': {
      if (game.rematchPending) {
        const swap = game.rematchSwap || m.swap;
        game.rematchPending = false;
        if (net.role === 'host') startRematch(swap);
        else netSend(Net.encode.rematchAccept(swap));
      } else {
        game.rematchOffer = { swap: m.swap };
        net.statusText = T('Соперник предлагает реванш');
      }
      renderSide(game.snap || snapshot());
      break;
    }
    case 'rematch_accept': {
      game.rematchPending = false;
      if (net.role === 'host' && game.snap?.finished) startRematch(!!m.swap);
      break;
    }
    case 'rematch_decline': {
      game.rematchPending = false; game.rematchOffer = null;
      net.statusText = T('Соперник отклонил реванш');
      renderSide(game.snap || snapshot());
      break;
    }
    case 'rematch_start': {
      if (net.role === 'host') break;
      net.hostBlack = !!m.hostBlack;
      net.mySide = net.hostBlack ? 'w' : 'b';
      net.statusText = T('Партия началась');
      startNetworkGame(m.seed, { mySide: net.mySide, hostBlack: net.hostBlack });
      break;
    }
    case 'chain_end': {
      core.end_chain();
      refresh();
      break;
    }
    case 'promo_free': {
      core.choose_free_promotion(m.sq[0], m.sq[1], m.kind);
      refresh();
      break;
    }
    case 'picked': {
      game.peerPicked = m.sq;
      break;
    }
    case 'clock': {
      if (net.role === 'joiner') core.clock_sync(m.phase, m.phaseLeft, m.moveLeft);
      break;
    }
    default: break;
  }
}
function onNetPeerLost() {
  const net = game.net;
  if (!net || net.phase === 'closed' || net.phase === 'failed') return;
  net.connected = false;
  if (game.active && net.active) {
    net.resume = true;
    core.set_paused(true);
    net.statusText = T('Связь потеряна…');
    scheduleReconnect();
    refresh();
  } else if (!game.active) {
    net.statusText = T('Соперник отключился');
    renderLobbyNet();
  }
}
function onNetDisconnected() {
  const net = game.net;
  if (!net || net.phase === 'closed' || net.phase === 'failed') return;
  if (!net.want && net.relay && !net.relay.want) return;
  net.connected = false;
  if (game.active && net.active) {
    net.resume = true;
    core.set_paused(true);
    net.statusText = T('Связь потеряна…');
    scheduleReconnect();
    refresh();
  } else if (!game.active) {
    // Соединение в лобби пропало: пробуем восстановить.
    net.statusText = T('Связь потеряна…');
    scheduleReconnect();
    renderLobbyNet();
  }
}

// ------------------------- сеть: действия -------------------------
function sendLocalMove(snap) {
  if (game.mode !== 'network' || !game.net || !game.net.active) return;
  const lm = game.localMove;
  if (!lm) return;
  netSend(Net.encode.move(lm.from, lm.to, lm.captured, lm.promo || null));
  try {
    netSend(Net.encode.hash(snap.ply, BigInt(core.position_hash())));
  } catch (_) {}
}
function onSquareClick(f, r) {
  if (!game.active) return;
  const snap = game.snap;
  if (!snap || snap.finished || game.interrupted || snap.paused || snap.pendingPromotion) return;
  if (snap.locked) return;
  if (game.mode === 'computer' && snap.turn === game.aiSide) return;
  if (game.mode === 'network') {
    if (!game.net || !game.net.active || snap.turn !== game.mySide) return;
  }
  sound.unlock();
  core.click(f, r);
  const s2 = snapshot();
  const grew = s2.history.length > snap.history.length;
  game.localMove = null;
  if (grew) {
    const rec = s2.history[s2.history.length - 1];
    game.localMove = { from: rec.from, to: rec.to, captured: s2.lastCapture, promo: null };
    if (!s2.pendingPromotion) sendLocalMove(s2);
  }
  refresh();
}
function choosePromo(kind) {
  if (!game.active) return;
  const snap = game.snap || snapshot();
  if (!snap.pendingPromotion) return;
  const free = !!snap.promotionFree;
  const sq = snap.pendingPromotion;
  core.choose_promotion(kind);
  const s2 = snapshot();
  if (game.mode === 'network' && game.net && game.net.active) {
    if (free) {
      netSend(Net.encode.promoFree(sq, kind));
    } else if (game.localMove) {
      game.localMove.promo = kind;
      sendLocalMove(s2);
    }
  }
  game.localMove = null;
  refresh();
}
function togglePause() {
  if (!game.active || !game.snap) return;
  const snap = game.snap;
  if (snap.finished || game.interrupted) return;
  const on = !snap.paused;
  core.set_paused(on);
  if (game.mode === 'network' && game.net && game.net.active) {
    netSend(Net.encode.pause(on));
    game.net.statusText = on ? T('Вы поставили паузу') : T('Вы сняли паузу');
  }
  refresh();
}
function netOfferDraw() {
  if (!game.net || !game.net.active || game.snap?.finished) return;
  if (game.drawPending) return;
  game.drawPending = true;
  netSend(Net.encode.drawOffer());
  game.net.statusText = T('Вы предложили ничью');
  renderSide(game.snap || snapshot());
}
function netAcceptDraw() {
  if (!game.net || !game.net.active) return;
  game.drawOffer = false;
  core.agree_draw();
  netSend(Net.encode.drawAccept());
  game.net.statusText = T('Ничья по согласию');
  refresh();
}
function netDeclineDraw() {
  if (!game.net || !game.net.active) return;
  game.drawOffer = false;
  netSend(Net.encode.drawDecline());
  game.net.statusText = T('Вы отклонили ничью');
  renderSide(game.snap || snapshot());
}
function netResign() {
  if (!game.net || !game.net.active || game.snap?.finished) return;
  core.resign(game.mySide || 'w');
  netSend(Net.encode.resign());
  game.net.statusText = T('Вы сдались');
  refresh();
}
function netProposeRematch() {
  if (!game.net || !game.net.active || !game.snap?.finished) return;
  if (game.rematchPending) return;
  game.rematchPending = true;
  netSend(Net.encode.rematch(!!game.rematchSwap));
  game.net.statusText = T('Вы предложили реванш');
  renderSide(game.snap || snapshot());
}
function netAcceptRematch() {
  if (!game.net || !game.net.active || !game.rematchOffer) return;
  const swap = game.rematchOffer.swap;
  game.rematchOffer = null;
  if (game.net.role === 'host') startRematch(swap);
  else {
    netSend(Net.encode.rematchAccept(swap));
    game.net.statusText = T('Ждём начала реванша…');
    renderSide(game.snap || snapshot());
  }
}
function netDeclineRematch() {
  if (!game.net || !game.net.active || !game.rematchOffer) return;
  game.rematchOffer = null;
  netSend(Net.encode.rematchDecline());
  game.net.statusText = T('Вы отклонили реванш');
  renderSide(game.snap || snapshot());
}
function startRematch(swap) {
  const net = game.net;
  if (!net) return;
  let hostBlack = net.hostBlack;
  if (swap) hostBlack = !hostBlack;
  net.hostBlack = hostBlack;
  net.mySide = hostBlack ? 'b' : 'w';
  const seed = randomSeed();
  netSend(Net.encode.rematchStart(seed, hostBlack));
  net.statusText = T('Партия началась');
  startNetworkGame(seed, { mySide: net.mySide, hostBlack });
}

// ------------------------- ход игры: обновление -------------------------
function refresh() {
  if (!core) return;
  let snap;
  try { snap = snapshot(); } catch (_) { return; }
  if (game.active) {
    const prev = game.snap;
    if (prev) {
      afterSnap(prev, snap);
      if (snap.history.length > prev.history.length) {
        animateMove(squares, el.board, snap, snap.history[snap.history.length - 1]);
      }
    }
    renderBoard(snap);
    renderSide(snap);
    renderOverlays(snap);
    // Отправка «взятой фигуры» сопернику.
    if (game.mode === 'network' && game.net && game.net.active) {
      const sel = snap.selected || null;
      const prevSel = game.lastPicked || null;
      if (JSON.stringify(sel) !== JSON.stringify(prevSel)) {
        game.lastPicked = sel;
        netSend(Net.encode.picked(sel));
      }
    }
  }
  game.snap = snap;
}
function afterSnap(prev, snap) {
  // звуки ходов
  if (snap.history.length > prev.history.length) {
    const rec = snap.history[snap.history.length - 1];
    if (rec && rec.captured) sound.play('capture');
    else sound.play('move');
  }
  if (prev.trans === 0 && snap.trans > 0 && !snap.finished) sound.play('twilight');
  if (!prev.finished && snap.finished) {
    if (!game.interrupted) finalizeLog('');
    sound.play('win');
    if (game.net && game.mode === 'network') {
      if (!game.net.statusText || game.net.statusText === T('Партия началась')) game.net.statusText = T('Партия окончена');
    }
  }
}

// ------------------------- модалки -------------------------
function openModal(kind, title, html) {
  modalKind = kind;
  setText(el.modalTitle, title);
  el.modalBody.innerHTML = html;
  el.modal.hidden = false;
  el.modalCard && (el.modalCard.scrollTop = 0);
}
function closeModal() {
  modalKind = null;
  el.modal.hidden = true;
  el.modalBody.innerHTML = '';
}
function chipHtml(group, value, label, on) {
  return `<button type="button" class="chip${on ? ' on' : ''}" data-group="${group}" data-value="${value}">${label}</button>`;
}
function rulesHtml() {
  const r = settings.rules;
  const hyb = r.nature === 'hybrid';
  const parts = [];
  parts.push(`<div class="field"><div class="label">${T('Режим игры')}</div><div class="chips">`
    + chipHtml('nature', 'hybrid', T('Сумерки'), r.nature === 'hybrid')
    + chipHtml('nature', 'chess', T('Шахматы'), r.nature === 'chess')
    + chipHtml('nature', 'checkers', T('Шашки'), r.nature === 'checkers')
    + `</div></div>`);
  if (hyb) {
    parts.push(`<div class="field"><div class="label">${T('Смена фаз')}</div><div class="chips">`
      + chipHtml('phaseMode', 'by_moves', T('По ходам'), r.phaseMode === 'by_moves')
      + chipHtml('phaseMode', 'time', T('По времени'), r.phaseMode === 'time')
      + chipHtml('phaseMode', 'auto', T('Авто'), r.phaseMode === 'auto')
      + `</div></div>`);
  }
  if (hyb && r.phaseMode === 'by_moves') {
    const lenChips = (group, cur) => [2, 3, 4, 5, 6, 7, 8].map((n) => chipHtml(group, String(n), String(n), cur === n)).join('');
    parts.push(`<div class="field"><div class="label">${T('ДЛИНА ФАЗЫ · ПОЛНЫХ ХОДОВ')} · ${T('шахматы')}</div><div class="chips">${lenChips('chessMoves', r.chessMoves)}</div></div>`);
    parts.push(`<div class="field"><div class="label">${T('ДЛИНА ФАЗЫ · ПОЛНЫХ ХОДОВ')} · ${T('шашки')}</div><div class="chips">${lenChips('checkersMoves', r.checkersMoves)}</div></div>`);
    parts.push(`<div class="field"><div class="chips">`
      + chipHtml('starterEnds', '1', T('Фазу заканчивает начинающий: да'), r.starterEnds)
      + chipHtml('starterEnds', '0', T('Фазу заканчивает начинающий: нет'), !r.starterEnds)
      + chipHtml('hideSwitchHint', '1', T('Подсказка до смены: скрыта'), r.hideSwitchHint)
      + chipHtml('hideSwitchHint', '0', T('Подсказка до смены: видна'), !r.hideSwitchHint)
      + `</div></div>`);
  }
  if (hyb && r.phaseMode === 'time') {
    parts.push(`<div class="field"><div class="label">${T('ДЛИНА ФАЗЫ · СЕКУНДЫ')} · ${T('шахматы')}</div>`
      + sliderHtml('chessLen', 5, 60, r.chessLen, ' с') + `</div>`);
    parts.push(`<div class="field"><div class="label">${T('ДЛИНА ФАЗЫ · СЕКУНДЫ')} · ${T('шашки')}</div>`
      + sliderHtml('checkersLen', 5, 60, r.checkersLen, ' с') + `</div>`);
  }
  if (hyb && r.phaseMode === 'auto') {
    parts.push(`<div class="field"><div class="label">${T('МАКСИМУМ АВТОСМЕНЫ')}</div>`
      + sliderHtml('autoMax', 10, 60, r.autoMax, ' с') + `</div>`);
  }
  parts.push(`<div class="field"><div class="label">${T('ВРЕМЯ ХОДА')}</div>`
    + sliderHtml('moveTime', 10, 180, r.moveTime, ' с') + `</div>`);
  if (hyb) {
    parts.push(`<div class="field"><div class="label">${T('ПРЕВРАЩЕНИЕ')}</div><div class="chips">`
      + chipHtml('promotion', '1', T('Пешка → выбор фигуры'), r.promotion)
      + chipHtml('promotion', '0', T('Пешка → всегда ферзь'), !r.promotion)
      + `</div></div>`);
    parts.push(`<div class="field"><div class="chips">`
      + chipHtml('mandatoryCapture', '1', T('Взятие: да'), r.mandatoryCapture)
      + chipHtml('mandatoryCapture', '0', T('Взятие: нет'), !r.mandatoryCapture)
      + chipHtml('maxChain', '1', T('Цепочка: максимальная'), r.maxChain)
      + chipHtml('maxChain', '0', T('Цепочка: любая'), !r.maxChain)
      + chipHtml('crownNonPawns', '1', T('Дамки: все фигуры'), r.crownNonPawns)
      + chipHtml('crownNonPawns', '0', T('Дамки: только пешки'), !r.crownNonPawns)
      + chipHtml('kingEscape', '1', T('Король уходит: да'), r.kingEscape)
      + chipHtml('kingEscape', '0', T('Король уходит: нет'), !r.kingEscape)
      + chipHtml('damkaPawnQueen', '1', T('Пешка-дамка → ферзь'), r.damkaPawnQueen)
      + chipHtml('captureForward', '1', T('Бить только вперёд'), r.captureForward)
      + chipHtml('promotionEndsChain', '1', T('Превращение в бою завершает ход'), r.promotionEndsChain)
      + `</div></div>`);
  } else {
    parts.push(`<div class="field"><div class="label">${T('ПРЕВРАЩЕНИЕ')}</div><div class="chips">`
      + chipHtml('promotion', '1', T('Пешка → выбор фигуры'), r.promotion)
      + chipHtml('promotion', '0', T('Пешка → всегда ферзь'), !r.promotion)
      + chipHtml('moveTimer', '1', T('Таймер хода в классике'), r.moveTimer)
      + chipHtml('noMoveLoss', '1', T('Нет хода — поражение'), r.noMoveLoss)
      + chipHtml('noMoveLoss', '0', T('Нет хода — ничья'), !r.noMoveLoss)
      + `</div></div>`);
  }
  return parts.join('');
}
function sliderHtml(key, min, max, val, suffix) {
  return `<div class="slider-row"><input type="range" data-slider="${key}" min="${min}" max="${max}" step="1" value="${Math.round(val)}">`
    + `<span class="val" data-val="${key}">${Math.round(val)}${suffix}</span></div>`;
}
function openSettings() {
  sound.unlock();
  const r = settings.rules;
  const html = `
    <div class="settings-grid">
      <div class="set-section">
        <div class="label">${T('ПРАВИЛА ПАРТИИ')}</div>
        ${rulesHtml()}
      </div>
      <div class="set-section">
        <div class="label">${T('ЗВУК И МУЗЫКА')}</div>
        <div class="field"><div class="chips">
          <button type="button" class="chip${settings.sound ? ' on' : ''}" data-sound="1">${T('Звуки: включены')}</button>
          <button type="button" class="chip${!settings.sound ? ' on' : ''}" data-sound="0">${T('Звуки: выключены')}</button>
        </div></div>
        <div class="field"><div class="label">${T('ГРОМКОСТЬ ЗВУКОВ')}</div>
          ${sliderHtml('soundVol', 0, 100, settings.soundVol, '%')}</div>
        <div class="field"><div class="chips">
          <button type="button" class="chip${settings.music ? ' on' : ''}" data-music="1">${T('Музыка: включена')}</button>
          <button type="button" class="chip${!settings.music ? ' on' : ''}" data-music="0">${T('Музыка: выключена')}</button>
        </div></div>
        <div class="field"><div class="label">${T('ГРОМКОСТЬ МУЗЫКИ')}</div>
          ${sliderHtml('musicVol', 0, 100, settings.musicVol, '%')}</div>
        <div class="label">${T('ИНТЕРФЕЙС')}</div>
        <div class="field"><div class="label">${T('Язык')}</div>
          <select class="lang-select" id="langSelect">${LANGS.map((l) => `<option value="${l}"${l === core.lang() ? ' selected' : ''}>${l.toUpperCase()}</option>`).join('')}</select></div>
        <div class="field"><div class="chips">
          <button type="button" class="btn small" id="setRulesBtn">${T('Правила')}</button>
          <a class="btn small" href="../" style="text-decoration:none;display:inline-block">${T('canvas-версия')}</a>
        </div></div>
        <p class="hint">${T('Логи хранятся в памяти до конца сессии; журнал можно скачать .txt.')}</p>
      </div>
    </div>
    <div class="settings-foot">
      <div class="hint" id="setSummary">${core.rules_code()} · ${core.rules_summary()}</div>
      <button type="button" class="btn primary" id="setDone">${T('Готово')}</button>
    </div>`;
  openModal('settings', T('Настройки'), html);
  const body = el.modalBody;
  const applyRules = () => {
    core.set_rules(settings.rules);
    saveSettings();
    const sum = document.getElementById('setSummary');
    if (sum) sum.textContent = core.rules_code() + ' · ' + core.rules_summary();
    // Если идёт партия — код правил обновился; доска/панель обновятся в цикле.
    // В лобби демо-партия перезапускается уже по новым правилам.
    if (!game.active) { renderLobby(); startDemo(); }
  };
  body.querySelectorAll('.chip[data-group]').forEach((b) => {
    b.addEventListener('click', () => {
      const g = b.dataset.group, v = b.dataset.value;
      const r = settings.rules;
      switch (g) {
        case 'nature': r.nature = v; break;
        case 'phaseMode': r.phaseMode = v; break;
        case 'chessMoves': r.chessMoves = Number(v); break;
        case 'checkersMoves': r.checkersMoves = Number(v); break;
        case 'starterEnds': r.starterEnds = v === '1'; break;
        case 'hideSwitchHint': r.hideSwitchHint = v === '1'; break;
        case 'promotion': r.promotion = v === '1'; break;
        case 'mandatoryCapture': r.mandatoryCapture = v === '1'; break;
        case 'maxChain': r.maxChain = v === '1'; break;
        case 'crownNonPawns': r.crownNonPawns = v === '1'; break;
        case 'kingEscape': r.kingEscape = v === '1'; break;
        case 'damkaPawnQueen': r.damkaPawnQueen = v === '1'; break;
        case 'captureForward': r.captureForward = v === '1'; break;
        case 'promotionEndsChain': r.promotionEndsChain = v === '1'; break;
        case 'moveTimer': r.moveTimer = v === '1'; break;
        case 'noMoveLoss': r.noMoveLoss = v === '1'; break;
        default: break;
      }
      applyRules();
      rebuildRulesSection(applyRules);
    });
  });
  body.querySelectorAll('.chip[data-sound]').forEach((b) => {
    b.addEventListener('click', () => {
      settings.sound = b.dataset.sound === '1';
      sound.setSound(settings.sound, settings.soundVol);
      saveSettings();
      body.querySelectorAll('.chip[data-sound]').forEach((x) => x.classList.toggle('on', x.dataset.sound === (settings.sound ? '1' : '0')));
    });
  });
  body.querySelectorAll('.chip[data-music]').forEach((b) => {
    b.addEventListener('click', () => {
      settings.music = b.dataset.music === '1';
      if (settings.music) sound.unlock();
      sound.setMusic(settings.music, settings.musicVol);
      saveSettings();
      body.querySelectorAll('.chip[data-music]').forEach((x) => x.classList.toggle('on', x.dataset.music === (settings.music ? '1' : '0')));
    });
  });
  body.querySelectorAll('input[data-slider]').forEach((inp) => {
    inp.addEventListener('input', () => {
      const k = inp.dataset.slider; const val = Number(inp.value);
      const out = body.querySelector(`[data-val="${k}"]`);
      if (out) out.textContent = k.endsWith('Vol') ? val + '%' : val + ' с';
      if (k === 'soundVol') { settings.soundVol = val; sound.setSound(settings.sound, val); saveSettings(); }
      else if (k === 'musicVol') { settings.musicVol = val; sound.setMusic(settings.music, val); saveSettings(); }
      else {
        settings.rules[k] = val;
        applyRules();
      }
    });
  });
  const langSel = body.querySelector('#langSelect');
  if (langSel) langSel.addEventListener('change', () => { setLang(langSel.value); openSettings(); });
  const rr = body.querySelector('#setRulesBtn');
  if (rr) rr.addEventListener('click', () => openRules());
  const done = body.querySelector('#setDone');
  if (done) done.addEventListener('click', () => { closeModal(); renderLobby(); });
}
function rebuildRulesSection(applyRules) {
  // Проще перерисовать модалку настроек, сохранив позицию прокрутки.
  const scroll = el.modalBody.parentElement ? el.modalBody.parentElement.scrollTop : 0;
  openSettings();
  if (el.modalBody.parentElement) el.modalBody.parentElement.scrollTop = scroll;
}
function openRules() {
  const r = settings.rules;
  const bullets = [];
  const T_ = T;
  if (r.nature === 'hybrid') {
    bullets.push(r.mandatoryCapture ? T_('Бить обязательно; серию нужно продолжать.') : T_('Можно без взятия; серию можно закончить.'));
    bullets.push(r.maxChain ? T_('Брать можно только самую длинную серию взятий.') : T_('Достаточно любого взятия, длина серии не важна.'));
    bullets.push(r.crownNonPawns ? T_('Дамками становятся все фигуры, а не только пешки.') : T_('Дамками становятся только пешки.'));
    bullets.push(r.kingEscape ? T_('Король под боем может уйти тихим ходом, даже когда есть обязательное взятие другой шашкой.') : T_('Если бьёт другая шашка, король под боем обязан участвовать в общем бою (но сам бить не обязан).'));
    bullets.push(r.captureForward ? T_('Простые шашки бьют только вперёд.') : T_('Простые шашки бьют и вперёд, и назад.'));
    bullets.push(r.damkaPawnQueen ? T_('Пешка, ставшая дамкой, при переходе в шахматы становится ферзём.') : T_('Пешка-дамка возвращается в пешки; ферзь — только на последнем ряду.'));
  } else {
    bullets.push(T_('Мат завершает партию, пат — ничья.'));
    bullets.push(r.promotion ? T_('Превращение пешки: игрок сам выбирает фигуру.') : T_('Превращение пешки: всегда в ферзя.'));
    if (r.nature === 'chess') bullets.push(T_('Рокировки и взятия на проходе нет — это упрощённые правила XV века.'));
  }
  const html = `<p class="rule-line">${escapeHtml(core.rules_summary())}</p>`
    + `<div class="code-row"><code class="rules-code" id="rulesModalCode">${escapeHtml(core.rules_code())}</code>`
    + `<button type="button" class="icon-btn" id="rulesModalCopy" title="${T('Копировать')}">⧉</button></div>`
    + `<ul class="rules-list">${bullets.map((b) => `<li>${escapeHtml(b)}</li>`).join('')}</ul>`;
  openModal('rules', T('Правила'), html);
  const cp = el.modalBody.querySelector('#rulesModalCopy');
  if (cp) cp.addEventListener('click', () => copyText(core.rules_code(), T('Код скопирован')));
}

// ------------------------- тост / буфер -------------------------
function showToast(text) {
  el.toast.textContent = text;
  el.toast.hidden = false;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.toast.hidden = true; toastTimer = null; }, 2200);
}
async function copyText(text, okMsg) {
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      await navigator.clipboard.writeText(text);
      showToast(okMsg);
      return;
    }
  } catch (_) {}
  try {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed'; ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    document.execCommand('copy');
    ta.remove();
    if (okMsg) showToast(okMsg);
  } catch (_) {}
}

// ------------------------- события -------------------------
function bindEvents() {
  el.modeChips.addEventListener('click', (e) => {
    const b = e.target.closest('.chip[data-mode]');
    if (!b) return;
    settings.mode = b.dataset.mode;
    saveSettings();
    if (settings.mode !== 'network' && game.net && !game.active) cancelNet();
    renderLobby();
  });
  el.difficultyChips.addEventListener('click', (e) => {
    const b = e.target.closest('.chip[data-diff]');
    if (!b) return;
    settings.difficulty = b.dataset.diff;
    saveSettings();
    renderLobby();
  });
  el.sideChips.addEventListener('click', (e) => {
    const b = e.target.closest('.chip[data-side]');
    if (!b) return;
    settings.humanSide = b.dataset.side;
    saveSettings();
    renderLobby();
  });
  el.playBtn.addEventListener('click', () => {
    sound.unlock();
    dismissHints();
    if (settings.mode === 'network') { createRoom(); return; }
    startLocalGame();
  });
  el.hintsOk.addEventListener('click', dismissHints);
  // Как в canvas-версии: клик по демо-доске тоже начинает вашу партию.
  el.demoBoard.addEventListener('click', () => {
    if (game.active || el.lobby.hidden || settings.mode === 'network') return;
    sound.unlock();
    dismissHints();
    startLocalGame();
  });
  el.settingsBtn.addEventListener('click', openSettings);
  // «Новая партия» в лобби перезапускает демонстрацию (как в canvas; new_game → fresh_demo).
  el.lobbyNewBtn.addEventListener('click', () => { sound.unlock(); startDemo(); });
  el.rulesToggle.addEventListener('click', () => { rulesOpen = !rulesOpen; renderLobby(); });
  el.settingsBtn2.addEventListener('click', openSettings);
  el.rulesBtn.addEventListener('click', openRules);
  el.rulesBtn2.addEventListener('click', openRules);
  el.modalClose.addEventListener('click', closeModal);
  el.modal.addEventListener('click', (e) => { if (e.target === el.modal) closeModal(); });

  el.createRoomBtn.addEventListener('click', createRoom);
  el.joinRoomBtn.addEventListener('click', () => joinRoom(el.joinCode.value));
  el.joinCode.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); joinRoom(el.joinCode.value); } });
  el.cancelRoomBtn.addEventListener('click', cancelNet);
  el.copyRoomCode.addEventListener('click', () => copyText(game.net?.room || '', T('Код скопирован')));
  el.copyInvite.addEventListener('click', () => copyText(Net.inviteLink(game.net?.room || ''), T('Ссылка скопирована')));
  el.copyRulesCode.addEventListener('click', () => copyText(core.rules_code(), T('Код скопирован')));

  el.board.addEventListener('click', (e) => {
    const sq = e.target.closest('.sq');
    if (!sq) return;
    onSquareClick(Number(sq.dataset.f), Number(sq.dataset.r));
  });
  el.promoPieces.addEventListener('click', (e) => {
    const b = e.target.closest('[data-promo]');
    if (b) choosePromo(b.dataset.promo);
  });
  el.pauseBtn.addEventListener('click', togglePause);
  el.resumeBtn.addEventListener('click', togglePause);
  el.drawBtn.addEventListener('click', netOfferDraw);
  el.acceptDrawBtn.addEventListener('click', netAcceptDraw);
  el.declineDrawBtn.addEventListener('click', netDeclineDraw);
  el.resignBtn.addEventListener('click', netResign);
  el.rematchBtn.addEventListener('click', netProposeRematch);
  el.acceptRematchBtn.addEventListener('click', netAcceptRematch);
  el.declineRematchBtn.addEventListener('click', netDeclineRematch);
  el.swapBtn.addEventListener('click', () => {
    game.rematchSwap = !game.rematchSwap;
    renderSide(game.snap || snapshot());
  });
  el.newBtn.addEventListener('click', startLocalGame);
  el.menuBtn.addEventListener('click', goMenu);
  el.logBtn.addEventListener('click', downloadLog);

  el.chatForm.addEventListener('submit', (e) => {
    e.preventDefault();
    const text = el.chatInput.value.trim();
    if (!text || !game.net || !game.net.active) return;
    el.chatInput.value = '';
    appendChat(true, text);
    netSend(Net.encode.chat(text));
  });
  // Первый жест — разбудить звук (политика браузеров).
  document.addEventListener('pointerdown', () => sound.unlock(), { passive: true });
  // Реконнект при возврате на вкладку.
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && game.net && game.net.active && !game.net.connected) {
      if (game.net.relay) game.net.relay.reconnect();
    }
  });
  window.addEventListener('beforeunload', () => {
    if (game.net && game.net.active && game.net.relay) {
      try { game.net.relay.sendMsg(Net.encode.bye(T('закрыт вами'))); } catch (_) {}
    }
  });
  // Клавиши
  window.addEventListener('keydown', (e) => {
    if (modalKind) { if (e.key === 'Escape') { e.preventDefault(); closeModal(); } return; }
    const tgt = e.target;
    const typing = tgt && (tgt.tagName === 'INPUT' || tgt.tagName === 'TEXTAREA' || tgt.tagName === 'SELECT' || tgt.isContentEditable);
    if (typing) return;
    if (!game.active) return;
    if (e.key === 'Escape') {
      if (game.snap && game.snap.selected) { core.deselect(); refresh(); }
      return;
    }
    if (e.code === 'Space') {
      e.preventDefault();
      if (game.snap && !game.snap.finished && !game.interrupted && !game.snap.pendingPromotion) togglePause();
    }
  });
}

// ------------------------- цикл -------------------------
let lastTs = 0;
let clockT = 0;
function loop(ts) {
  const dt = lastTs ? Math.min(0.1, (ts - lastTs) / 1000) : 0;
  lastTs = ts;
  if (core) {
    try { core.tick(dt); } catch (_) {}
    refresh();
    aiStep();
    demoLoop(dt);
    // Хост шлёт часы гостю дважды в секунду.
    if (game.active && game.mode === 'network' && game.net && game.net.active && game.net.role === 'host' && game.snap && !game.snap.finished) {
      clockT -= dt;
      if (clockT <= 0) {
        clockT = 0.5;
        try {
          const s = game.snap;
          netSend(Net.encode.clock(s.phase === 'chess' ? 0 : 1,
            Math.round(Math.max(0, s.phaseLeft) * 10), Math.round(Math.max(0, s.moveLeft) * 10)));
        } catch (_) {}
      }
    }
  }
  requestAnimationFrame(loop);
}

// ------------------------- запуск -------------------------
function buildDomRefs() {
  const ids = ['lobby', 'game', 'modeChips', 'difficultyRow', 'sideRow', 'difficultyChips', 'sideChips',
    'netLobby', 'netLobbyIdle', 'createRoomBtn', 'joinCode', 'joinRoomBtn', 'netLobbyRoom', 'lobbyRoomCode',
    'copyRoomCode', 'lobbyInviteLink', 'copyInvite', 'cancelRoomBtn', 'lobbyNetStatus', 'playBtn',
    'settingsBtn', 'lobbyNewBtn', 'rulesSummary', 'rulesCode', 'copyRulesCode', 'rulesBtn', 'rulesToggle', 'rulesBody',
    'demoMoves', 'demoTip',
    'board', 'promo', 'promoPieces', 'pauseVeil', 'pauseSub', 'resumeBtn', 'twilightVeil', 'twilightText',
    'capMobile', 'phaseBadge', 'sideStatus', 'phaseClock', 'phaseSub', 'phaseBar', 'turnDot', 'turnText',
    'playersLine', 'resultLine', 'moves', 'capturedRow', 'capWLabel', 'capBLabel', 'capW', 'capB', 'notes',
    'netPanel', 'netRoomLabel', 'netStatusLine', 'chatLog', 'chatForm', 'chatInput', 'pauseBtn', 'drawBtn',
    'resignBtn', 'acceptDrawBtn', 'declineDrawBtn', 'rematchBtn', 'acceptRematchBtn', 'declineRematchBtn', 'swapBtn',
    'newBtn', 'menuBtn', 'settingsBtn2', 'rulesBtn2', 'logBtn', 'modal', 'modalTitle', 'modalBody',
    'modalClose', 'toast', 'demoBoard', 'demoPhase', 'demoClock', 'demoSub', 'demoBar', 'demoDot',
    'demoTurn', 'hints', 'hintsOk', 'verLabel', 'topDemo'];
  for (const id of ids) el[id] = $(id);
  el.modalCard = el.modal.querySelector('.modal-card');
}
async function boot() {
  buildDomRefs();
  await init();
  core = new Core();
  // Версия DOM-оболочки: v0.0.1d_<ядро> (вторая часть — из Cargo.toml, через ядро).
  try { el.verLabel.textContent = core.version_label(); } catch (_) {}
  // Второе ядро — для демо-партии в лобби (аттракт-режим).
  try { demoCore = new Core(); } catch (_) { demoCore = null; }
  loadSettings();
  // Язык: сохранённый — оставляем; иначе определяем по стране IP (не блокируя старт).
  const sl = savedLang();
  if (sl && core.lang() !== sl) core.set_lang(sl);
  sound.setSound(settings.sound, settings.soundVol);
  sound.setMusic(settings.music, settings.musicVol);
  core.set_rules(settings.rules);
  buildBoard();
  bindEvents();
  applyAllI18n();
  renderLobby();
  renderLobbyNet();
  showScreen('lobby');
  initLanguage(); // асинхронно: при отсутствии выбора уточнит язык по IP
  // ?room=CODE — автовход по ссылке-приглашению.
  try {
    const roomParam = new URLSearchParams(location.search).get('room');
    const code = Net.normalizeCode(roomParam || '');
    if (code) {
      settings.mode = 'network';
      saveSettings();
      renderLobby();
      setTimeout(() => joinRoom(code), 250);
    }
  } catch (_) {}
  requestAnimationFrame(loop);
}
boot().catch((e) => {
  console.error(e);
  const t = document.getElementById('toast');
  if (t) { t.hidden = false; t.textContent = 'Ошибка запуска: ' + (e && e.message ? e.message : e); }
});

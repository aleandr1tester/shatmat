# ShatMat in 5 minutes

A short cheat sheet: what the game is, how to make the first move and what to
do if something is wrong. Details are in [README.en.md](../README.en.md),
technical notes in [TECHNICAL.md](TECHNICAL.md).

## What it is

Chess and checkers on one board. A game starts as chess; after several moves the
"twilight" sweeps in — the pieces turn into checkers and the rules change. Then
everything turns back, and so on several times, until somebody wins.

## Start

1. Download the archive from the releases page:
   <https://github.com/aleandr1tester/shatmat/releases/latest>.
2. Unpack it into any folder (nothing needs to be installed).
3. Run `shatmat.exe`.

You need Windows 10/11 (64-bit) and OpenGL 3.3. More in "If something is wrong"
below.

## First move

- At startup a demonstration is running — the computer plays against itself. The
  sidebar shows how a game works: moves, clocks, score, "switch in N moves". The
  board stays fully visible; above it there is a "Demo…" label (the result at
  the end of the demo).
- Press **"Play"** in the right panel, `Space`, or click the board (the label) —
  your game starts. By default,
  you are White and the computer is Black. The panel has a **"You play": white /
  black** chip (before the game starts) — pick Black and the computer plays White
  and moves first.
- Click your piece (it is highlighted), then click a highlighted square — the
  move is made.
- Changed your mind? Click the piece again or click an empty square to clear the
  selection.

Keys: `Space` — pause (click the "PAUSED" plate to resume), `R` — new game,
`H` — rules, `Esc` — clear selection.

## Three modes

The mode is in "Settings", the "Game mode" column:

- **Twilight** (default) — chess and checkers replace each other;
- **Simplified 15th-century chess** — chess only, no change of nature, no
  castling and no en passant;
- **Russian checkers 8×8** — checkers only, the classical setup (12 checkers on
  dark squares each).

## What is important to know

- **Twilight**: "by moves" (default — 6 full moves of chess, then 4 of
  checkers) or "by time" (20 s of chess, 10 s of checkers). The sidebar shows
  what is on and how much is left, with the "switch in N moves" caption.
- **In chess** — the usual moves. No castling, no en passant. A pawn on the last
  rank promotes with a choice of piece. Stalemate is not a draw: the twilight
  starts.
- **In checkers** every piece is a checker. Simple checkers move diagonally
  forward and backward and capture in any direction. Reaching the last rank
  makes a damka (it flies any distance).
- **The king in checkers** is a crowned checker: it moves and captures like a
  damka, but it can be captured. Losing the king loses the game. In chess the
  king cannot be captured: there it is check and mate.
- **Capturing is mandatory**, and a chain continues while there is something to
  take. The rule can be turned off in the settings.
- **Winning** — mate, a captured king, or the opponent has no pieces left.

## Where the rules and the guide are

The **"Rules"** button or the `H` key opens the guide: RULES, MODESHIFT, CHESS
and CHECKERS sections with interactive demos of moves and captures. A short
summary of the rules is always in the right panel.

## What to change in the settings

The **"Settings"** button:

- **Strength** — "easy" (looks a couple of moves ahead and may make a mistake),
  "medium", "hard", "expert" (the strongest and thinks the longest — up to 6 s);
- **phase switch** — by moves or by time, phase lengths; "Phase ends with its
  starter" (on by default);
- **rules** — mandatory capture, damkas, "King escapes from capture" and others;
- **traps** — prototype: stones and two-stone traps (modes: "for all" — like a mine, "anti-damka", "detention" — a web), the wall of figures (off by default);
- **look and feel** — sounds, music, font, move smoothness.

The opponent is switched by a chip in the panel: **"Two players"** (hot-seat) or
**"Computer"**. Network — enable "Network game" in the settings; one player
presses "Wait for opponent", the other enters the invitation code.

## If something is wrong

- **Does not start or a black screen** — OpenGL 3.3 is required. The reason is
  written to `logs/startup.log`. If the graphics card is old — put two Mesa
  files next to `shatmat.exe`, as described in [TECHNICAL.md](TECHNICAL.md)
  ("If the graphics card is older than OpenGL 3.3").
- **Factory settings back** — delete `settings.cfg` next to `shatmat.exe` (the
  pack choice is `packs/current.txt`, the language is `lang/current.txt`; see
  [TECHNICAL.md](TECHNICAL.md), "Files next to the game and resetting
  settings").
- **Where the logs are** — in the `logs/` folder next to the game.
- **The rules code is not accepted** — the code is from another game version.
  Take a code from the current version.
- **The network does not find the opponent** — both computers on the same
  subnet, UDP 47772 and TCP 47771 allowed in the firewall.
- **"Easy" still loses** — try "medium", "hard" or "expert": "easy" looks
  little and errs on purpose.

## Where to go next

- [README.en.md](../README.en.md) — the game, modes, settings, answers.
- [TECHNICAL.md](TECHNICAL.md) — how to build and how it works (for developers).
- [TRAPS.md](TRAPS.md) — the full trap rules.
- [CHANGELOG.md](CHANGELOG.md) — what changed in the versions.

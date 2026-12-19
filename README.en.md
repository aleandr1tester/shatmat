# ShatMat — pieces change their nature

A board game on a single board where chess and checkers take turns in the middle
of a game. A game starts as ordinary chess; after several moves the "twilight"
sweeps the board — the pieces flow into checkers and the rules change. Then
everything turns back, and so on several times.

Website with screenshots: <https://aleandr1tester.github.io/shatmat/>
(Russian version — <https://aleandr1tester.github.io/shatmat/ru/>).

A one-page cheat sheet: [ShatMat in 5 minutes](docs/QUICKSTART.en.md).

**About the name.** ShatMat is the brand; "Twilight" (ModeShift in other
languages) is the name of the main mode, where the nature of the pieces changes
during the game. Not to be confused with Twilight Chess: that name belongs to
other chess variants — Tony Paletta's GOAL variants and Frédéric Prost's
variant (ICGA Journal 32(2), 2009) — which have nothing to do with ShatMat.

## Download and run

The ready Windows archive is on the releases page:
<https://github.com/aleandr1tester/shatmat/releases/latest>.

1. Download the archive and unpack it into any folder.
2. Run `shatmat.exe`. Nothing needs to be installed.

You need Windows 10/11 (64-bit) and a graphics card with OpenGL 3.3 — virtually
every computer made since about 2012 has it. Disk space — about 30 MB. If the
game does not start, or you see a black screen, see "If something is wrong"
below.

## First game

- On first launch a **"First steps"** card appears in the lobby with three
  hints: how to start a game, why "pieces change their nature" and what the
  "switch in N moves" counter means. Dismiss it with "Got it" (or just start a
  game); the card is not shown again.
- At startup a demonstration is running: the computer plays against itself, and
  the sidebar shows what a game looks like — moves, clocks, score, journal. The
  board stays fully visible; above it there is a compact "Demo: the computer
  plays itself" label that shows the result when the demo game ends.
- Press **"Play"** in the right panel, the `Space` key, or click the board (the
  demo label) to start your game. By default, you play White against the
  computer; pick the side with the **"You play" chip: white / black** (before
  the game starts).
- Click your piece — it is highlighted, and the squares it can move to are
  marked. Click the square you want — the move is made.
- Changed your mind? Click the piece again or click an empty square to clear the
  selection. There is no "touch and move" penalty.
- The opponent is switched in the right panel: **"Two players"** (hot-seat) or
  **"Computer"**. The network mode appears when "Network game" is enabled in the
  settings. In the lobby the chips set up your upcoming game while an AI-vs-AI
  demo is running on the board.

Keys: `Space` — pause (click the "PAUSED" plate to resume), `R` — new game,
`H` — rules, `Esc` — clear selection.

The **"Rules"** button (or `H`) opens the guide: RULES, MODESHIFT, CHESS and
CHECKERS sections with interactive demos of moves and captures.

## What happens on the board

**Twilight (ModeShift)** is the change of the pieces' nature. A usual game
(the "Twilight" mode) goes like this: several moves of chess, then the pieces
become checkers, then chess again — and so on until somebody wins.

When the phase switches:
- **by moves** (default) — e.g. 6 full moves of chess, then 4 full moves of
  checkers; the sidebar shows how many are left;
- **by time** — e.g. 20 seconds of chess, then 10 seconds of checkers (or random
  intervals from 10 seconds up to a chosen maximum).

Phase lengths and the switch mode are set in "Settings". During the switch the
moves freeze for a moment, a wave of light runs from the centre of the board,
and the pieces change.

**While the pieces are chess.** The moves are ordinary, check and mate work.
Two modern rules are absent: castling and en passant. A pawn on the last rank
becomes a queen or another piece (your choice by default). Stalemate is not a
draw: the twilight starts instead, and the game goes on.

**While the pieces are checkers.** Every piece becomes a checker. Simple
checkers move diagonally forward **and backward** (this differs from classical
Russian checkers) and capture in any direction. A checker that reaches the last
rank becomes a damka: it flies along a diagonal any distance and stays a damka
even if it leaves the last rank.

**In checkers the king** is a crowned checker. It moves and captures like a
damka, but it can be captured. Losing the king loses the game. In the chess
phase the king cannot be captured: there it is check and mate.

**Capturing in checkers is mandatory** (unless you turn the rule off in the
settings), and a capture chain continues while there is something to take. A
checker that reaches the last rank during a chain becomes a damka and continues
capturing as a damka.

**How you win:** mate, a captured king, or the opponent has no pieces left.
**Draws:** king against king; a lone king against a king and one strong piece;
in classical checkers — 15 moves without captures by damkas and threefold
repetition.

## Three modes

The mode is chosen in "Settings", in the "Game mode" column:

- **Twilight** (hybrid) — the main mode, on by default: chess and checkers
  replace each other, everything described above works.
- **Simplified 15th-century chess** — chess only, no change of nature and no
  castling or en passant. Win by mate, stalemate is a draw.
- **Russian checkers 8×8** — checkers only, the classical setup (12 checkers on
  dark squares each). Simple checkers move forward only, capture in any
  direction, damkas fly, capturing is mandatory. No move — a loss; draws — 15
  moves without captures, three damkas against one, a damka against a damka,
  threefold repetition.

Settings that do not apply to the chosen mode are greyed out — they cannot be
pressed, but their values are kept: go back to Twilight and everything is as it
was.

## Traps (prototype)

There is a **"Traps"** switch in the settings (off by default). It is an
extension of Twilight: stones and traps are added to the usual rules.

- **Stones.** Every captured piece gives its owner stones: a pawn or a man — 1,
  a strong piece — 2. The king gives none.
- **Placing a stone.** In the checkers phase, instead of moving a piece you may
  place a stone from your hand on a free inner intersection — not in a crowd (at
  most one piece around it) and only where an open passage leads from your own
  edge of the board. A solid row of enemy pieces cuts that passage — this is the
  "wall of figures": while there is no gap in it, no stone can be placed behind
  the wall.
- **Trap.** Two of your stones on a cell's diagonal (on its opposite corners)
  form a trap. If the cell holds an enemy piece that has already left its
  starting square, the trap springs at once; if the cell is empty, it waits for
  a piece to step on it or pass through it. Your own pieces and unmoved pieces
  are never caught. What a trap does to a caught piece depends on the mode (the
  chips next to the "Traps" switch):
  - **"for all"** — like a mine: any piece except the king perishes together
    with the stones; the king takes no part in traps;
  - **"anti-damka"** — takes away the damka's freedom of movement: a damka
    becomes a simple checker, the king loses its damka and moves like an
    ordinary checker; a simple checker perishes;
  - **"detention"** — a web: the piece freezes on the cell until the phase
    switches (checkers → chess) and can neither move nor capture — you can take
    it with an ordinary capture. The stones stay, and the trap waits for the
    next one.
- **In the chess phase stones sleep**: no trap can be placed, and a trap under a
  piece does not spring. On the next switch to checkers all full traps spring at
  once (a cell with the king or an unmoved piece is skipped).
- **"Opponent's traps: visible / hidden"** — a chip below "Trap type: …", **visible**
  by default (everything as before). When **hidden**, the opponent's stones stay
  visible — you can see that stones are there and guess a trap — but their
  zones, threat rings and the melting of a stone pair into an outline are not
  drawn: each player sees only their own traps. The computer does not see your
  mines either: it neither avoids them nor counts them as a threat, while still
  using its own traps. Works against the computer and over a network; in hotseat
  there is nothing to hide on one screen, so the chip is inactive. A trap is
  revealed when it springs. Both trap sub-options — "Trap type: …" and
  "Opponent's traps: …" — are shown in the settings only when traps are on.
  The chip is not part of the rules code (like difficulty and player side):
  the log gets a line "Opponent's traps: …", and over the network the flag
  travels in the greeting.

Traps are a prototype: the full rules and open questions are in
[docs/TRAPS.md](docs/TRAPS.md).

## Settings

The **"Settings"** button in the right panel. There you can change:

- **Game mode** — Twilight, 15th-century chess or Russian checkers.
- **Computer strength** — easy, medium, hard, expert.
- **Phase switch** — by moves or by time; phase lengths; "Phase ends with its
  starter"; "Hide the switch hint" (then you do not see how much is left).
- **Rules** — mandatory capture, "Damkas: all" or "Damkas: pawns only", "King
  escapes from capture", "Capture forward only", "No move — loss", "Pawn-damka →
  queen", traps, the mine mode and "Opponent's traps: visible / hidden".
- **Look and feel** — sounds and music, font, move smoothness, captured-piece
  stacks, mate trajectories.
- **Network** — enable network play, host side, chat in the pause window.
- **Game logs** — on or off.

The hint at the bottom of the window explains the selected setting.

**Rules code.** The settings contain a short code (e.g. `S3HW-5RTAB`) that
describes the chosen rules completely. You can copy it, give it to another
player or paste it into the "Rules code" field — and all settings are applied at
once. A code from an older version may not fit: the game is a prototype, the
rules change and the code changes with them.

**Settings are saved** in `settings.cfg` next to `shatmat.exe` and are picked up
at the next launch. Delete the file and the game returns to the factory
settings.

## Computer

The strength is chosen in the settings:

- **Easy** — looks a couple of moves ahead and picks a random move among
  reasonable ones. It may make a mistake, but it will not give away a queen for
  free and will notice a mate in one.
- **Medium** — thinks longer and looks deeper; clearly stronger than Easy.
- **Hard** — thinks longer and looks deeper.
- **Expert** — the strongest level: looks even deeper and thinks the longest
  (up to 6 seconds a move).

By default, you play White. The panel has a **"You play": white / black** chip —
it is shown in Computer mode before the game starts (and after it ends, before
"New game"). Pick Black — the computer plays White and makes the first move.

The computer does not cheat: it sees only what you see and respects every rule
of the phase, including mandatory captures and capture chains. While it thinks,
its move clock runs and the phase clock stands still.

## Two players and network

- **Two players** — hot-seat, two players at one computer, moves alternate.
- **Network** — enable "Network game" in the settings and the "Network" mode
  appears in the panel. One player presses "Wait for opponent" — that is the
  host: they set the rules, the time and the side. White always moves first: by
  default the host plays White and starts; if the host picked Black, the guest
  makes the first move. The second player enters the
  invitation code (or the address) and connects. Both computers must be on the
  same local network; if the opponent is not found — allow the game the ports
  **UDP 47772** and **TCP 47771** in the Windows firewall. The chat is in the
  pause window (if the host enabled it). The connection is encrypted.

  **After a game** in network mode there is a **"Rematch"** button: a new seed,
  and you can swap colours (the clickable **"Swap colours: on/off"** line
  under the clock). During a game the bottom row has **"Draw"** (an offer the
  opponent accepts or declines) and **"Resign"**. If the connection drops, the
  game is restored: the guest reconnects automatically and the host sends the
  state with the move history — draw counters and repetitions are kept. The
  whole scenario is covered by the headless selftest `tools/check_net.py`
  (`shatmat --net-selftest`).

  Limits: local network only (no internet play), Windows, one opponent; the
  host sets the rules and the side.

## Custom pieces, sounds and fonts

All of these can be replaced:

- **Packs** — folders in `packs/`: a set of piece pictures, sounds and music.
  The settings show the choice of packs. Copy `packs/standard`, replace the
  pictures and `name=` in `pack.txt` — you get your own set.
- **Sounds** — `sounds/`: `move`, `capture`, `twilight` (`.wav` or `.mp3`).
  **Music** — `music/`: `theme.wav` is the system theme; it ships switched off
  as `-theme.wav` — rename it to `theme.wav` and it plays first. Your own
  tracks: `1.name.mp3`, `2.name.mp3`… (files starting with `0` or `-` are off).
- **Fonts** — `fonts/`: put `.ttf`/`.otf` files there, restart the game and
  switch the font with the "Font" button in the settings.

Details are in `packs/README.txt`, `fonts/README.txt` and
[docs/TECHNICAL.md](docs/TECHNICAL.md).

## Logs, journal and playback

Every game is written to `logs/` next to the game by default — one text file per
game. Writing can be turned off in the settings ("Game logs"). The log is saved
as the game goes: if the game crashes, a `game-autosave-…txt` draft with the
latest moves stays in `logs/`.

After a game the result card has a **"Journal"** button (the move list, the text
can be selected and copied) and a **"Playback"** one (step through the game
ply by ply, with animation on the board). The last capture is shown on the board
in slow motion.

## If something is wrong

- **The game does not start, black screen or an OpenGL error.** OpenGL 3.3 is
  required. The reason is written to `logs/startup.log`. If the graphics card is
  old (e.g. Intel HD 3000) — put two software OpenGL (Mesa) files next to
  `shatmat.exe`. The details are in
  [docs/TECHNICAL.md](docs/TECHNICAL.md) ("If the graphics card is older than
  OpenGL 3.3").
- **I want the factory settings back.** Delete `settings.cfg` next to
  `shatmat.exe` — the game will recreate it at the next launch. The same resets
  the pack choice (`packs/current.txt`) and the chosen language
  (`lang/current.txt`). The list of files and what else can be deleted is in
  [docs/TECHNICAL.md](docs/TECHNICAL.md) ("Files next to the game and resetting
  settings").
- **Where are the logs.** In `logs/`; `startup.log` there explains a failed
  start.
- **The rules code is not accepted.** Most likely it is from another game
  version: the format changed together with the rules. Take a code from the
  current version.
- **The network game does not find the opponent.** Both computers must be on
  the same subnet; allow the ports UDP 47772 and TCP 47771 in the firewall. You
  can also connect by address `IP:port`.
- **An old game looks strange in playback.** The rules could have changed —
  old games are parsed by the rules of their version.

## What's new

- **0.25.1** — "Traps" (prototype): stones for captured pieces, mines of two
  stones, the "Mine" cycler, the wall of figures; auto-switch — minimum 20
  seconds.
- **0.25.0** — the "Pawn-damka → queen" chip, the damka keeps its crown, the
  rules code is always 9 characters.
- **0.24.5** — full UI translation into five languages.

The full history is in [docs/CHANGELOG.md](docs/CHANGELOG.md).

## For developers

How to build, how the rules code works (45 bits), checks, the AI tournament —
all in [docs/TECHNICAL.md](docs/TECHNICAL.md). Nearby:

- [docs/CODE_MAP.md](docs/CODE_MAP.md) — code map: modules, types, where to change what.
- [docs/BALANCE.md](docs/BALANCE.md) — AI strength and balance measurements.
- [docs/PLAN.md](docs/PLAN.md) — improvement plan; [docs/BACKLOG.md](docs/BACKLOG.md) — ideas.
- [docs/TRAPS.md](docs/TRAPS.md) — trap rules; [docs/CHANGELOG.md](docs/CHANGELOG.md) — version history; [docs/GLOSSARY.md](docs/GLOSSARY.md) — terms in 6 languages.

## License

The sources are open but **non-commercially**:
[PolyForm Noncommercial 1.0.0](LICENSE). The game may be used, copied, modified
and distributed for personal, educational, research and charitable purposes.
Commercial use requires a separate permission from the author.

Contributions are accepted under [CLA.md](CLA.md). Third-party fonts, sounds and
libraries are described in [THIRD-PARTY.md](THIRD-PARTY.md).

# ShatMat — pieces change their nature

A board-game prototype: one board, two games. The pieces go through a twilight
transition — a wave from the centre of the board turns chess pieces into
checkers (and back), and the rules change with them. The mode changes by time
or by moves.

Project page with screenshots: <https://aleandr1tester.github.io/shatmat/>
(Russian version — <https://aleandr1tester.github.io/shatmat/ru/>).

## How to play

- On launch you see the normal game screen, but the game has not started yet:
  the board is under a matte veil, the timers are stopped, and **Rules** and
  **Settings** are active on the right. Start the game with the **Play** button
  in the right panel or with the `Space` key; there is no separate centre
  button.
- If you pause, clicking the **PAUSE** plate resumes the game.
- The **Rules** window has tabs **Rules / Pieces**: general rules open by
  default, and the **Pieces** tab opens the reference.
- Click a piece to select it, click a highlighted square to make a move.
- `Space` — pause, `R` — new game, `H` — rules, `Esc` — clear selection.
  Text in the rules window can be selected and copied with the mouse.
- Only the outline of the side to move pulses softly, and only on pieces that
  have a legal move: blocked pieces and the opponent's pieces do not blink.
  All pieces stay in place — there is no global "breathing" or size change.
- Moves and captures have short sounds; twilight has a noise wave. Each sound
  plays once and does not loop; the long twilight sound is not restarted while
  it is still playing.
- A capture uses the capture sound, not the move sound. Twilight plays on its
  own audio channel, so a move or capture does not cut it off.
- Sounds and music can be enabled or disabled in **Settings**.
- Your own sounds can be placed in the `sounds` folder next to the program:
  `move`, `capture`, `twilight` as `.wav` or `.mp3` (if both exist, `.mp3` wins).
- The right panel shows: the current phase, the countdown, whose turn it is,
  the move log, phase times and the opponent. By default you play against the
  computer as White; switch to two-player play with the opponent chip in the
  panel.
- The **Pieces** button in the **Rules** window opens the reference: first
  choose the game (Chess/Checkers), then a piece. On the left is the piece
  image, on the right are the **How it moves** and **How it captures**
  sections, and at the bottom are a mini-board and the **Move demo** /
  **Capture demo** buttons with animation. You can return to the rules from the
  reference with the **Rules** button.

## Settings

The **Settings** button in the panel:

- enable or disable sounds;
- sound source: built-in or WAV/MP3 from the `sounds` folder;
- enable or disable music; `theme.wav` is the system theme and plays first,
  then user `.wav`/`.mp3` ordered by the number in the name (`1.…`, `2.…`) on a separate
  channel and is not interrupted by move sounds. When the track ends it starts
  again automatically;
- pawn promotion: cycler **Pawn → Choose piece** (default) or **Pawn → Always
  queen**;
- pawn-damka: **Crowned pawn → queen** (default) or **Crowned pawn → pawn** — what a
  pawn that became a checker king in checkers turns into when the nature shifts
  to chess: a queen wherever it stands, or a pawn again (then only a pawn on the
  last rank becomes a queen);
- phase change: **By time** or **By moves**;
  - **By time**: **Fixed** (by default chess 20 s, checkers 10 s) or
    **Random** — then each change lasts a random interval from 10 s to the
    chosen maximum (up to 60 s), and the next interval differs from the
    previous one;
  - **By moves**: within one move there is always one game; the phase changes
    by the count of full moves — after the chosen number of moves by each side.
    Both sides know how many moves are left. Each move has a time of 10–180 s;
    when it runs out, the move passes to the opponent. The large panel timer
    shows the remaining time, and the caption below it reads "the move will
    pass to the opponent";
- mandatory capture in checkers: on or off;
- piece icons on checkers: king with a crown, knight, bishop, rook, queen;
  pawns stay without icons;
- crowning of non-pawns: **Checker kings: all** (default) or **Checker kings:
  pawns**;
- mate trajectories: separate **Attack** (red lines to the king) and
  **Surrounding** (yellow lines of pieces covering escape squares); both are
  on by default;
- interface font: Noto Sans by default (Cyrillic + Latin, including Turkish
  letters); the **Font** button cycles the built-in Noto Sans and custom fonts
  from the `fonts` folder; arrows `→ ← ↑ ↓` and other rare symbols missing from
  the main font come from the built-in fallback Noto Sans Symbols (trimmed to
  arrows, ~3 KB);
- captured pieces in columns beside the board (black on the left, white on
  the right by default), heaviest first, at most eight per column, shown as
  checkers in the checkers phase; the **Captured** switch cycles the layout
  (black left -> white left -> hidden) on click;
- move smoothness: from 0.05 to 0.60 seconds.

### Settings are saved

Every setting — rules, difficulty, look, sound, network — is written to
`settings.cfg` next to `shatmat.exe` and picked up on the next launch. No file
(or a broken one) means factory defaults; deleting the file resets everything.
The format is plain `key=value` and can be edited by hand.

The start-screen demo plays by the same rules as your settings: phase lengths,
switch mode and checkers rules come from there. Pack choices (pieces, sounds,
music) still live in `packs/current.txt` and also survive a restart.

## System requirements

- **Windows 10 or 11, 64-bit.** Nothing to install: unpack the archive and run
  `shatmat.exe`.
- **OpenGL 3.3** from the graphics card and its driver — any card from about
  2012 onwards has it. Without OpenGL 3.3 the game shows an error dialog and
  writes the reason to `logs/startup.log`.
- Disk space: about 30 MB with the resources; game logs are written next to the
  game in the `logs` folder.
- Memory: the game needs about 130 MB, so even a 1 GB machine has plenty
  left over.
- Network play: both computers on the same subnet, ports **UDP 47772** and
  **TCP 47771** allowed in the Windows firewall.

### If the graphics card is older than OpenGL 3.3

For example Intel HD 3000 (2011): its driver only supports OpenGL 3.1. The game
still runs on a software renderer: put two files from the
[Mesa for Windows](https://github.com/pal1000/mesa-dist-win/releases) build
(`x64` folder of `mesa3d-*-release-msvc.7z`) next to `shatmat.exe`:

    opengl32.dll
    libgallium_wgl.dll

That is software OpenGL (llvmpipe): it works on any CPU, takes ~60 MB, and is
slower — around 10–20 frames per second. The game enables its lite mode
automatically (fewer effects, frame cap); force it with `SHATMAT_LITE=1`. The
folder with these DLLs can be deleted at any time.

## Game modes

The mode is chosen in Settings, right column — "Game mode", three buttons:

- **ModeShift (hybrid)** — the main mode, on by default: the nature of the pieces
  changes during the game, the king can be captured, all ShatMat rules apply.
- **Simplified 15th-century chess** — 8×8 chess without nature changes; win by
  mate (stalemate is a draw), pawn promotion with a piece choice (default). No
  castling and no en passant — see below.
- **Classic Russian checkers 8×8** — its own setup: 12 checkers per side on dark
  squares. Men move forward only, capture in any direction, kings fly, capturing
  is compulsory, "Chain: any" by default. Promotion during a capture ends the
  move, and having no move means a loss. Draws: 15 full moves (30 half-moves)
  with kings only and no captures, threefold repetition, three kings against one
  and one king against one — also after 15 full moves without captures.

Settings that mean nothing in the chosen mode are shown greyed out and cannot be
clicked. Their values are not reset: switch back to hybrid and everything is as
it was.

Modes share a few options:

- **Touch-move** — the tournament input rule: a selected piece cannot be
  deselected while it has legal moves. Works in all three modes, off by default.
- **Capture forward only** (checkers) — a variant instead of Russian rules: men
  capture forward only. Off by default.
- **King escapes capture**, **Kings: all pieces** — twilight rules, inactive in
  the classic modes.

The guide (`H`) has the sections **Rules · ModeShift · Chess · Checkers**: the
twilight section demonstrates nature changes and the king, the checkers section
shows capture chains and crowning.

### Simplified 15th-century chess (no castling, no en passant)

Classic chess in ShatMat is the game as it stood at the end of the 15th century:
the long-range queen and bishop, the pawn's double step, checkmate and stalemate.
Two rules that appeared later are deliberately left out:

- **castling** — spread in the 16th century and took its modern shape in the 19th;
- **en passant** — appeared together with the pawn's double step and settled in the
  16th–19th centuries.

Rules could be invented not only long ago but also today — yet we chose not to drag
in everything that piled up over five centuries: the set stays simpler, clearer and
more honest. So there is no 50-move rule, no threefold repetition and no
"insufficient material" — just mate, stalemate and our own draw rules.

## Rules code

There is one rules code, and it is complete: **7 characters** like `S3HW-5RT`
(31 bits of data plus four bits of the format version, 5 bits per character). It
restores the settings bit for bit — no rounding and no "field missing in this mode".
Two personal settings stay outside the code — **Touch-move** and the **Move timer**
switch (the move time limit itself is in the code); Touch-move and **Promotion
during a capture ends the move** travel over the network as separate flags, so in
a network game both sides have the same values.
With the **Crowned pawn → queen** chip on, the code becomes **9 characters** —
`S3HW-5RTAB`: 10 extension bits (an extension version and the new flag) are
added to the old 35 bits. The chip only applies in twilight: in classic chess
and checkers it is greyed out, and the code there is always 7 characters.

> **Starting with this version 0.23.0, new rules codes are used, and they will not work in
> previous versions.** The format changed: the old 4-character code was a preview and the
> 8-character one with a checksum was sent over the wire. Now there is one code — 7
> characters with the format version — and an old string is honestly rejected ("Invalid
> code"). In a network game both sides must be on this version.
>
> **Since 0.25.0**, with the **Crowned pawn → queen** chip on, the code is 9 characters
> with 10 extension bits (twilight only: in classic chess and checkers the chip is
> greyed out and the code is always 7 characters). 7-character codes read as "chip off", and with the chip off
> the game still emits the 7-character code — so old and new builds understand each
> other as long as the new chip is not enabled. Old builds reject the 9-character
> code, so in a network game with the chip on both sides must be on the new version.

The same code lives in three places:

- **Settings** — the "game rules code" block: you see it, copy it, paste it into
  the `XXXX-XXX` field and press **Apply**;
- **Network window** — the invite code `XXXX-XXXX` is the player ID; each player
  broadcasts their rules in the discovery beacon, so the "players nearby" list
  shows the rules before you connect;
- **Logs** — in the game log header, so a replay is reproduced exactly.

There is no checksum: the code is short, the alphabet has no look-alike characters
(I, L, O and U are excluded and normalised on input anyway), and a code written by
a build with a different layout is rejected by the format version in the high bits.

Over the network the rules travel as **bytes**, not text: the channel is already
encrypted and authenticated (Noise_XX), so there is no need to check integrity twice.

### How the code works

The rules code is 7 characters `XXXX-XXX`, or 9 characters `XXXX-XXXXX` with
the **Crowned pawn → queen** chip on: Base32 without look-alike letters
(`0-9A-Z` without `I`, `L`, `O`, `U`). Seven characters of 5 bits each are
35 bits: **31 bits of payload** plus **4 bits of the format version** in the
high bits, with no checksum. In the 9-character code the low 35 bits are
exactly the old code, and the high 10 bits are the extension.

| bits | stored |
|---|---|
| 0 | phase change by moves (0 — by time) |
| 1 | random auto-switch |
| 2 | pawn promotion: choose a piece |
| 3 | mandatory capture |
| 4 | any piece crowns |
| 5 | longest capture chain only |
| 6–7 + 27 | chess phase length in full moves, 1–8 |
| 8–11 | chess phase time, 5–60 s in steps of 5 |
| 12–15 | checkers phase time, 5–60 s in steps of 5 |
| 16–19 | auto-switch maximum, 10–60 s in steps of 5 |
| 20–25 | move time, 10–180 s in steps of 5 |
| 26 | the king under attack may escape capture |
| 28–30 | checkers phase length in full moves, 1–8 |
| 31–34 | format version: the nature and two checkers flags |
| 35–37 | extension version (9-character code only): 1 |
| 38 | the **Crowned pawn → queen** chip (9-character code only) |
| 39–44 | reserved for future rules, zero |

The version encodes the nature (hybrid/chess/checkers) and two checkers flags
("capture forward only", "no move — loss"). A code with another layout version
is rejected.

**The extension — 9 characters.** With the **Crowned pawn → queen** chip on, the
code becomes 9 characters: the low 35 bits are exactly the old code (format
version + payload), the high 10 bits are the extension. The extension version
(bits 35–37) rejects a foreign layout of the high bits, bit 38 is the chip
itself, bits 39–44 are reserved for future rules and must be zero. With the
chip off the code is the old 7-character one — old builds understand it. With
the chip on it is 9 characters: old builds reject it (wrong length).

Why one flag cost +2 characters. A character is 5 bits, and 7 characters
(35 bits) are fully used; adding even one bit needs another character. 8
characters are already the player ID (`XXXX-XXXX`, 40 random bits), and in the
code input field it must not be confused with a rules code, so the next free
size is 9 characters (45 bits). Of the 10 extension bits, 3 are the extension
version, 1 is the chip itself and 6 are reserved for future rules: the next
such chip will not change the code length again. Squeezing the old fields was
not an option: the meaning of the old bits would change and every previous
code would stop decoding. The first 7 characters of the 9-character code are
exactly the old code: chip off — the old 7-character code, chip on — the same
plus 2 characters.

There are no free bits in the 31-bit payload. The **"Hide the switch hint"**
rule (`hide_switch_hint`) uses spare value 15 in a field that is unused in
that mode: the chess phase time in "by moves" and "random" modes, and the
auto-switch maximum in fixed-time mode. Valid values there are 0..11 and
0..10, so old codes never contain 15 and read as "hint shown". A rule that
changes the game cannot hide in a spare value: an old build would read the
code as ordinary and play by different rules. That is why the new chip lives
in the extension rather than in spare values.

Input is normalised: upper case, `O`→`0`, `I`/`L`→`1`, dashes, pluses and
spaces ignored. Over the network the rules travel as bytes: 1 version byte +
4 payload bytes, plus 1 extension byte when the chip is on (5 or 6 bytes):
the channel is already encrypted and authenticated.

**The invite code** (`XXXX-XXXX`) is the player ID, not the rules: 8 characters
of the same alphabet, 40 random bits, no version and no checksum.

The network adapts to the code length by itself. A beacon with a 7-character
code is the old 21 bytes; with a 9-character code it is 23 bytes: old builds
accept only 21 and simply do not see a neighbour with the chip on, while with
the chip off everything works as before. The greeting: version 1 carries 5
bytes of rules (chip off), version 2 carries 6 bytes (with the extension); old
builds reject version 2, and a new build with the chip off sends the old
version 1.

### Capacity

Formally the payload is 31 bits (about 2.15 billion values). But that is not
"millions of rules": the game has **dozens** of meaningful rule sets — three
natures, three phase-change modes and small option sets (promotion, capture,
crowning, chain, king, capture direction, no-move outcome, switch hint). The
code is not a combination space; it is a short string to copy, dictate and
find in a log.

## Custom pieces and packs

The standard set lives in the pack `packs/standard/pieces/` — that is the
"Built-in" option in Settings. It is a pack like any other, so it is easy to
use as a template: copy `packs/standard` to `packs/my-set`, replace the images
and change `name=` in `pack.txt`.

**A pack** is a folder `packs/<name>/` with a `pack.txt` inside, containing
`pieces/`, `sounds/` and `music/` (any one of them is enough). In Settings a
pack appears as a separate option in each list: you can take the pieces from a
pack and keep the built-in sounds, or the other way round.

There is no separate `pieces/` folder next to the game any more: every set is
a pack. If you still have an old `pieces/` folder with files or set subfolders,
it keeps working: the selected pack wins, then files in `pieces/`, then the
standard pack.

Requirements: PNG RGBA with a transparent background, a 512×512 square
(256×256 is fine), the piece centred, height about 85–90% of the canvas, no
shadow, square, text or watermarks. Names: `white_pawn.png` …
`white_king.png` and the same `black_*.png`; `.svg` works too and is
preferred. The full list of names and requirements is in `packs/README.txt`.

You can also use vector pieces: place `.svg` files with the same names
(`white_pawn.svg`, …). The game prefers SVG over PNG. SVG is rendered at any
size without quality loss. Checkers can be replaced too:
`white_checker.svg`, `black_checker.svg`, and optionally
`white_damka.svg`, `black_damka.svg`, `white_royal.svg`, `black_royal.svg`
(the royal pawn). If a damka or royal image is missing, the crown or dot is
drawn on top of the normal checker.

## Custom fonts

The default interface font is **Noto Sans**: it covers Cyrillic and Latin,
including Turkish letters, and reads noticeably better at small sizes. Place
`.ttf` or `.otf` files in the `fonts` folder next to the program and restart the
game. In the settings press the **Font** button to cycle through fonts: the
built-in Noto Sans and custom fonts go in a circle. Details are in
`fonts/README.txt`.

## Logs and journal

Log recording is on by default. Files are stored in the `logs` folder next to
`shatmat.exe`: one text file per game. It contains the start and end time, the
mode, phase times, the result, every move (side, piece, coordinates, capture,
phase), the total number of moves and separately for White and Black. An
interrupted game is saved too, with a note.

In the settings you can disable recording: **Game logs**.

After a game, the result card has a **Journal** button — a window with the move
journal; the text can be selected and copied. Next to it is **Review**: a list
of all half-moves; clicking a move shows it on the board with animation; there
are **Back** and **Forward** buttons.

## After the game

The result card is translucent and sits above the panel without covering the
board. On the board, the last capture is shown in slow motion: who captured
whom and in which mode — chess or checkers. On mate, attack lines to the king
are shown on the board, and the card lists the pieces that delivered mate; this
can be disabled in the **Mate · trajectories** setting.

## Modes

- **Two players** — two players at one board, taking turns.
- **Against the computer** — you play White, the computer answers with Black.
  Before its move it pauses for 2–3 seconds and highlights the piece it is
  going to capture (a red ring and a line from its piece). While the computer
  is moving, the phase timer is stopped; twilight waits for its move to finish.
  It searches for its move in a separate thread: checkers search can be heavy
  and take seconds, but the window, clocks and animation never freeze.
  In checkers the computer is careful with the king: it does not put it under
  attack if there is a safe move, and it values the loss of the king very
  highly. Difficulty is chosen there as well: **easy** (moves almost
  randomly), **medium** (looks two half-moves ahead) and **hard** (three, with
  pruning). The computer respects all phase rules, including mandatory
  captures and jump chains. Its search sees the phase switch both by moves and
  by timer: in the timed mode it runs the phase clock (about 3 seconds per
  opponent half-move; the clock is paused while the computer thinks, as in the
  game), so the flip happens inside the variation — the computer sees in
  advance that a piece will become a checker or a checker king and does not
  give it away, and does not leave its king under attack after the flip. The
  exact time cannot be predicted, so in the timed mode this is a pace estimate,
  not a second-by-second calculation.
- **Over the network** — hidden until **Network game** is enabled in the
  settings. The game itself becomes the server: port 47771 opens
  automatically, nothing to configure. Players in the same local network find
  each other on their own; you can also connect by `IP:port` (for play over
  the internet the host needs a public IP or a forwarded port). The invite
  code in the network window is the player ID, `XXXX-XXXX`; the rules of every
  player travel in the discovery beacon and are shown in the "players nearby"
  list before you connect. The
  opponent pastes the code into the connect field: the game finds the peer
  on the network and shows their rules in advance. The connection
  is encrypted (Noise_XX + ChaCha20-Poly1305); keys live in `keys.bin` next
  to the game. If you copy the game folder to another computer, fresh keys
  are created automatically — the second machine gets its own ID, otherwise
  two copies with the same key would never find each other.
  **The host is whoever presses “Wait for opponent”** and sets the rules,
  the move time, the side and the game settings: by default the host plays
  White but may give White to the opponent (“Host plays: black”). The joining
  player inherits all of it and cannot change it — the settings say so.

  **The host owns the clock.** Twice a second it sends its timers to the guest,
  so the countdown, the nature switch and the turn change match for both.

  **Chat.** Before the game there is a short greeting, during it — a chat
  (lives 60 seconds and is never logged). If the host enabled “Chat in the
  pause window”, the pause plaque shows a five-line feed with an input field:
  write why you paused. Long messages wrap by words and the history scrolls
  with the wheel. The guest inherits this setting from the host.

  **Connection lost?** Moves are checked against a position hash: if they
  diverge, the game stops. A ping every 5 seconds detects a drop, and for
  25 seconds after it both sides try to restore the connection on their own —
  the game continues where it stopped, nothing to press. If the opponent closed
  the game, a plaque “The opponent left the game” appears instead of waiting.

## Starting position

The game starts from the classic setup: 16 pieces each — 8 pawns and 8 pieces
(rooks, knights, bishops, queen and king).

## Rules

### When the pieces are chess

- Classic moves: pawn, knight, bishop, rook, queen, king.
- No castling and no en passant.
- A pawn on the last rank becomes a queen. The settings have a cycler **Pawn →
  Always queen / Pawn → Choose piece** (the default is **Choose piece**: queen,
  rook, bishop or knight).
- A pawn that became a checker king in the checkers phase becomes a queen when
  the nature shifts to chess — wherever it stands: this is the **Crowned pawn →
  queen** chip (on by default). With the chip off it returns to being a pawn;
  then only a pawn on the last rank becomes a queen. If several pawns end up on
  the last rank at the transition, the choice is offered for one of them (of
  the side to move), and the rest become queens at once.
- Check and mate work: the king cannot be left under attack. In the chess
  phase the king cannot be captured — it is check or mate; if after twilight
  only the king that just moved is in check, the move is passed to it so it can
  escape.
- Stalemate is not a draw: twilight starts immediately and the fight goes on.

### When the pieces are checkers

- Simple checkers (at the start of the checkers phase — all pieces) move
  diagonally forward and backward, and capture in any direction. This is the
  hybrid difference from traditional Russian checkers, where a simple checker
  moves only forward.
- A checker stays on squares of its own colour: a diagonal move always keeps
  the square colour.
- You may move into attack if there is no mandatory capture.
- A simple checker that reaches the last rank becomes a checker king; checker
  kings fly diagonally any distance. **A checker king keeps its crown in later
  checkers phases**: a piece that became a checker king stays one, even if it
  has left the last rank. When the phase flips to checkers, a pawn on the last
  rank always becomes a checker king, and the other pieces on the last rank
  become ones with the **Checker kings: all** setting.
- The king in the checkers phase is a checker with a crown: it moves and
  captures like a checker king, but it can be told apart, captured and
  defeated (losing the king means defeat).
- How the king is captured: a checker king and the king itself capture it by
  stepping onto its square (always, even if there is a square behind it) or by
  jumping over it; a simple checker only by jumping, so a king at the edge with
  no square behind is out of its reach. If the landing square behind the king is
  occupied, a simple checker cannot take it — the king is protected.
- Mandatory capture applies to all checkers except the king: the king captures
  only when it wants to. If only the king can capture, quiet moves are also
  available. With **King escapes capture** on, a king under attack may leave by
  a quiet move even when another checker must capture; with it off the king must
  take part in the common capture.
- Capturing is mandatory; a capture chain continues while there is a target.
  A checker that reaches the last rank during a chain becomes a queen and
  continues the chain as a queen (in classic checkers promotion during a
  capture ends the move).
- Mandatory capture can be disabled in the settings: then you can move without
  capturing, and a started chain can be finished with the **Finish** button.
- If, with mandatory capture on, the only move is a capture, the checker that
  must capture pulses with a red ring; **FIGHT** lights up in the panel.
- With **Checker kings: all** any piece can become a checker king, including
  the king, knight, bishop, rook and queen: both by reaching the last rank and
  by standing on it when the phase flips to checkers. **Checker kings: pawns**
  leaves crowning only to pawns (a pawn on the last rank always becomes a
  checker king).
- In the **Pieces** reference checkers are described in three groups:
  **Pawns** (the pawn and all pieces with chess marks — the marks can be
  hidden in the settings), **Pawn-king** (an ordinary-looking pawn with a
  circle, but losing it means defeat, so watch it especially carefully) and
  **Queen**.
- If there is no move, the turn passes to the opponent. If both are stuck,
  twilight starts immediately and temporarily brings chess, to get out of the
  dead end.

### Twilight and mode change

- The transition lasts 1.7 seconds: moves freeze, a wave of light goes from the
  centre to the edges, and pieces flow into each other. Twilight does not start
  while a move animation, a capture chain or the computer's move is in
  progress: the move finishes first, then the phase changes.
- **By moves**: within one move the game does not change; after the chosen
  number of full moves (a move by each side) the phase changes — both sides know
  the sequence. Each move has a time of 10–180 s; when it runs out, the move
  passes to the opponent.
- After a move twilight appears with a 2-second pause, so the move result is
  visible before the game changes. If you already hold a piece, the pause
  waits for the move to finish and starts counting again. After twilight the
  computer waits at least 3 seconds before its move.
- The transition waits until the player finishes the capture chain.
- In checkers the transition is delayed while a situation is unresolved: if the
  side to move can capture the king or the kings stand next to each other — but
  no longer than 4 seconds. In chess a check does not delay the change: if after
  the flip only the king that just moved is in check, the move is passed to it.
- If both are stuck in the checkers phase, the transition starts immediately —
  this is a temporary exit to chess; after it the normal cycle continues.
- If the kings stand next to each other (horizontally, vertically or
  diagonally) when the transition is due, the shift is delayed up to 4
  seconds. If the kings are still adjacent, on the flip the side to move takes
  the opponent's king: such a position is impossible in chess. In checkers the
  kings capture diagonally only, so standing side by side horizontally is
  allowed — but dangerous before the nature shifts.
- Victory: mate, a captured king, or the opponent has no pieces left.

### Draws and "no move"

- **King against king.** If both sides have only kings left, a draw is declared
  after an empty half-move by each. Exception: if the kings stand on one
  diagonal and can capture each other, the game goes on.
- **A lone king against a king and one strong piece.** If one side has only a
  king and the other has a king and exactly one strong piece (queen, rook,
  bishop, knight; in checkers a checker king) and nothing else, a draw is
  declared after 20 half-moves without captures: such a position cannot be won.
  An extra pawn or a second piece on the strong side means it is no longer a
  dead position.
- **Classic checkers:** 15 full moves (30 half-moves) with checker kings only and
  no captures — a draw; three checker kings against one and a checker king
  against a checker king — also after 15 full moves without captures; threefold
  repetition of the position.
- **Classic chess:** stalemate is a draw. Other draws are as in the hybrid (king
  against king, lone king).
- **No move.** In classic checkers a side with no moves loses — or gets a draw
  if the **No moves: loss/draw** setting says so. In twilight and in classic
  chess "no move" is not a loss: in checkers the turn simply passes, and in
  chess it is stalemate (in the hybrid stalemate starts twilight).

## Download

The ready Windows build is on the releases page:
https://github.com/aleandr1tester/shatmat/releases/latest

Project page: <https://aleandr1tester.github.io/shatmat/>

## Build and run

```sh
cargo build --release
cargo run --release
```

Rules check:

```sh
cargo test
```


The application icon is `assets/icon.ico` (nine sizes, transparent
background). Regenerate it with `python tools/make_icon.py`; it is
embedded into the exe automatically by `build.rs` (needs `windres`
from MinGW; without it the build simply has no icon). The window icon
comes from `assets/icon-256.png`.
## Versions

The history of the game and all additions is in git:

```sh
git log --oneline
git show --stat HEAD
```

## Structure

- `src/game.rs` — rules: moves, captures, promotions, game statuses.
- `src/art.rs` — phase palettes, vector pieces and checkers, effects.
- `src/sound.rs` — move, capture and twilight sounds; reads the `sounds`
  folder.
- `src/logging.rs` — text game logs and the move journal.
- `src/main.rs` — window, layout, panel, move animation and replay, snapshot.
- `src/i18n.rs` — interface localisation (ru, en, es, de, fr, tr).
- `sounds/` — replaceable WAV/MP3 files: `move`, `capture`, `twilight`
  (same names, either extension).
- `music/` — background music: system `theme.wav` first, then user files ordered
  by the number in the name (`1.artist-track.mp3`, `2.artist-track.mp3`).
- `packs/` — packs: pieces, sounds and music in one set. `packs/standard` is
  the standard set ("Built-in") and the template for your own pack (see
  `packs/README.txt`).
- `lang/` — interface translations: `ru.po`, `en.po`, `es.po`, `de.po`,
  `fr.po`, `tr.po` (or `.mo`).
- `logs/` — game log files (see `logs/README.txt`).

## License

The source is open but **noncommercial**: [PolyForm Noncommercial 1.0.0](LICENSE).
You may use, copy, modify and distribute the game for personal, educational,
research and charitable purposes. Commercial use requires a separate permission
from the author.

Contributions are accepted under [CLA.md](CLA.md): by sending a patch you allow
relicensing of the project. Third-party fonts, sounds and libraries are listed
in [THIRD-PARTY.md](THIRD-PARTY.md).

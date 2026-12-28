# Web-версия ShatMat (прототип, wasm32)

Собрано на Rust → wasm32 + eframe/egui (WebGL2). Этап 1–2 плана
(`docs/WEB_PLAN.md`): **браузер + ИИ + хотсит**, без сети.

## Как собрать

Один раз:
- `rustup target add wasm32-unknown-unknown`
- `wasm-bindgen` 0.2.130 в PATH (версия как в Cargo.lock; готовый бинарник —
  [releases wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen/releases))

```
tools/build_web.ps1        # cargo build --target wasm32 + wasm-bindgen → docs/web/pkg
tools/serve_web.py         # локальный сервер → http://127.0.0.1:8123/
```

Раздаётся как статика: `docs/web/index.html` + `docs/web/pkg/` (js + wasm).
На GitHub Pages: `https://aleandr1tester.github.io/shatmat/web/`.

## Версия

Версия web-сборки — **`v0.0.1_0.26.4`**: первая часть — версия web-оболочки
(`WEB_VERSION` в `src/main.rs`), вторая — ядро desktop (`Cargo.toml`).
Так и на ярлыке в правом верхнем углу панели; на десктопе — просто `v0.26.4`
(`version_label()` в `src/main.rs`).

## Синхронизация с desktop

- **Правила игры и ИИ — общий код** (`src/game.rs`, `src/ai.rs`,
  `src/rulecode.rs`): правки desktop обязаны попадать и в web — пересобрать
  `tools/build_web.ps1`; `tools/check_all.py` проверяет, что
  `docs/web/pkg/shatmat_bg.wasm` не старше ядра (иначе — ошибка и релиз
  блокируется). Обновление версии ядра меняет вторую часть ярлыка
  (`v0.0.1_0.26.4`) автоматически.
- **Остальные расхождения** (список ниже) — сообщать пользователю отдельно,
  до релиза.

## Что работает

- лобби/attract-демо (ИИ–ИИ), подсказки первого запуска;
- партия с компьютером (4 уровня; ИИ считается синхронно в кадре);
- «Вдвоём» (хотсит), настройки, правила, разбор после партии, листание;
- 6 языков (`.po` зашиты в wasm), переключение языка в настройках;
- **настройки и язык сохраняются** в localStorage браузера (ключи `shatmat.settings`, `shatmat.lang`; формат тот же `ключ=значение`, что у `settings.cfg`), подсказки первого запуска больше не повторяются;
- **название ShatMat в шапке — ссылка** на сайт игры (в том же окне, подсказка «Перейти на главную страницу»);
- **ИИ в Web Worker** (`docs/web/ai_worker.js` + `pkg/ai_worker_bg.wasm`): поиск хода идёт в отдельном потоке, кадр не замирает даже на «Эксперте»; если воркер не поднялся — запасной синхронный расчёт;
- **звук** — WebAudio: встроенные `sounds/{move,capture,twilight,win}` зашиты в wasm, декодируются при старте, громкость из настроек (звук стартует после первого клика — политика браузера);
- **фигуры** — стандартный набор из `packs/standard/pieces/*.svg` зашит в wasm (тот же, что в десктопе, с плавным конём);
- меню/панель/доска — та же вёрстка, что на десктопе.

## Что пока НЕ работает / отличия от десктопа

- Музыки нет (`music.rs` — заглушка); эффекты играют через WebAudio.
- **Логи не пишутся на диск** (скачивание/хранение — TODO).
- **Сеть** — заглушка (`src/net_stub.rs`): «Сетевая игра» недоступна (этап 3 — Durable Objects).
- Паки/шрифты читаются с диска → в wasm недоступны: используются встроенные
  фигуры и шрифты egui; выбор паков/шрифтов из `packs/`/`fonts/` не действует.
- Вёрстка десктопная (1240 px), адаптива/мобильных пока нет.

## Код

- `src/main.rs` — `#[cfg(target_arch = "wasm32")] fn main()` (eframe::WebRunner),
  `spawn_bg` (на wasm — синхронно), cfg-гейты winapi-частей;
- `src/net_stub.rs` — заглушка net-модуля для wasm;
- `src/i18n.rs` — `include_str!` переводов на wasm, `navigator.language`;
- `src/music.rs` — стаб `set_music_root` для не-Windows;
- `src/*.rs` — `web_time::Instant/SystemTime` вместо `std::time` (в wasm std
  время не реализовано);
- `build.rs` — иконка exe не встраивается для wasm;
- `Cargo.toml` — зависимости разделены по target (`not(wasm32)` / `wasm32`).

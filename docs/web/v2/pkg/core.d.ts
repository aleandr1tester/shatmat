/* tslint:disable */
/* eslint-disable */

export class Core {
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Ничья по согласию.
     */
    agree_draw(): void;
    /**
     * Применить правила из 6 байт (гость получает их от хоста).
     */
    apply_rule_bytes(data: Uint8Array | number[]): boolean;
    /**
     * Применить код правил `XXXX-XXXXX`.
     */
    apply_rule_code(code: string): boolean;
    /**
     * Запасной ход ИИ (если Web Worker не ответил): случайный легальный ход.
     */
    auto_move(seed_lo: number, seed_hi: number): boolean;
    /**
     * Свободное превращение после смены фаз (сеть: пришёл `PromoFree`).
     */
    choose_free_promotion(f: number, r: number, kind: string): boolean;
    /**
     * Выбор фигуры превращения: `q`/`r`/`b`/`n`.
     */
    choose_promotion(kind: string): void;
    /**
     * Клик по клетке (выбор фигуры / ход) — как `Game::click`.
     */
    click(f: number, r: number): void;
    /**
     * Синхронизация часов от хоста (десятые доли секунды).
     */
    clock_sync(phase: number, phase_left10: number, move_left10: number): void;
    /**
     * Снять выбор (Esc).
     */
    deselect(): void;
    /**
     * Завершить серию взятий без хода (сеть: `ChainEnd`).
     */
    end_chain(): void;
    /**
     * Состояние для сети (`Game::export_state`).
     */
    export_state(): Uint8Array;
    /**
     * Применить ход по координатам (ИИ / сеть). `promo` — "" или буква
     * фигуры превращения (для обычного превращения; свободное — отдельно
     * через `choose_promotion`). Возвращает true, если ход найден и применён.
     */
    force_move(ff: number, fr: number, tf: number, tr: number, promo: string): boolean;
    /**
     * Восстановить состояние из сети (`Sync`).
     */
    import_state(data: Uint8Array | number[]): boolean;
    /**
     * Текущий код языка (`ru`, `en`, …).
     */
    lang(): string;
    /**
     * Полный текст лога партии (формат как у desktop/web canvas).
     * `interrupted` — причина, если партия прервана; иначе пусто.
     */
    log_text(start: string, mode: string, interrupted: string): string;
    constructor();
    /**
     * Хеш позиции десятичной строкой (для сверки партий по сети).
     */
    position_hash(): string;
    /**
     * Сдаться: `side` — кто сдался ("w"/"b").
     */
    resign(side: string): void;
    /**
     * 6 байт правил для приветствия по сети.
     */
    rule_bytes(): Uint8Array;
    /**
     * Код правил текущей партии (`XXXX-XXXXX`).
     */
    rules_code(): string;
    /**
     * Краткое описание правил (как в настройках canvas-версии).
     */
    rules_summary(): string;
    /**
     * Переключить язык интерфейса (сохраняется в cookie `shatmat.lang`).
     */
    set_lang(code: string): boolean;
    /**
     * Пауза (локальная/сетевая).
     */
    set_paused(on: boolean): void;
    /**
     * Применить правила из JS-объекта (поля — как в `rules` настроек v2).
     */
    set_rules(obj: any): void;
    /**
     * Начать новую партию с данным seed (две половины u64). Правила —
     * текущие (`set_rules` / `apply_rule_bytes`).
     */
    start_game(seed_lo: number, seed_hi: number): void;
    /**
     * Полный снимок состояния в JSON (см. docs/web/v2/app.js).
     */
    state_json(): string;
    /**
     * Тик таймеров/переходов (вызывать каждый кадр, dt в секундах).
     */
    tick(dt: number): void;
    /**
     * Перевод строки-идентификатора (как в canvas-версии; неизвестные — как есть).
     */
    tr(s: string): string;
    /**
     * Версия DOM-оболочки: `v0.0.1d_<версия ядра>` (вторая часть — из Cargo.toml).
     */
    version_label(): string;
}

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_core_free: (a: number, b: number) => void;
    readonly core_agree_draw: (a: number) => void;
    readonly core_apply_rule_bytes: (a: number, b: number, c: number) => number;
    readonly core_apply_rule_code: (a: number, b: number, c: number) => number;
    readonly core_auto_move: (a: number, b: number, c: number) => number;
    readonly core_choose_free_promotion: (a: number, b: number, c: number, d: number, e: number) => number;
    readonly core_choose_promotion: (a: number, b: number, c: number) => void;
    readonly core_click: (a: number, b: number, c: number) => void;
    readonly core_clock_sync: (a: number, b: number, c: number, d: number) => void;
    readonly core_deselect: (a: number) => void;
    readonly core_end_chain: (a: number) => void;
    readonly core_export_state: (a: number) => [number, number];
    readonly core_force_move: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => number;
    readonly core_import_state: (a: number, b: number, c: number) => number;
    readonly core_lang: (a: number) => [number, number];
    readonly core_log_text: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number];
    readonly core_new: () => number;
    readonly core_position_hash: (a: number) => [number, number];
    readonly core_resign: (a: number, b: number, c: number) => void;
    readonly core_rule_bytes: (a: number) => [number, number];
    readonly core_rules_code: (a: number) => [number, number];
    readonly core_rules_summary: (a: number) => [number, number];
    readonly core_set_lang: (a: number, b: number, c: number) => number;
    readonly core_set_paused: (a: number, b: number) => void;
    readonly core_set_rules: (a: number, b: any) => void;
    readonly core_start_game: (a: number, b: number, c: number) => void;
    readonly core_state_json: (a: number) => [number, number];
    readonly core_tick: (a: number, b: number) => void;
    readonly core_tr: (a: number, b: number, c: number) => [number, number];
    readonly core_version_label: (a: number) => [number, number];
    readonly main: (a: number, b: number) => number;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;

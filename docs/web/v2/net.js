// Сеть DOM-версии ShatMat: транспорт до релея (Cloudflare Worker + Durable
// Object) и кодирование сообщений — тот же протокол, что у desktop (net.rs)
// и canvas-версии (net_wasm.rs). Только WebSocket и JSON-обёртка релея.

export const RELAY_PRIMARY = 'wss://shatmat.ohyena.ru';
export const RELAY_FALLBACK = 'wss://shatmat-relay.ahiless88.workers.dev';

const ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
const ID_KEY = 'shatmat.id';

export const ROLE_OTHER = { host: 'joiner', joiner: 'host' };

/** Код комнаты / ID: только буквы алфавита (без I, L, O, U). */
export function randomCode(n, cryptoObj = globalThis.crypto) {
  const buf = new Uint8Array(n);
  if (cryptoObj && cryptoObj.getRandomValues) cryptoObj.getRandomValues(buf);
  else for (let i = 0; i < n; i++) buf[i] = Math.floor(Math.random() * 256);
  let s = '';
  for (let i = 0; i < n; i++) s += ALPHABET[buf[i] % ALPHABET.length];
  return s;
}

/** Нормализация кода комнаты: регистр, O→0, I/L→1, без дефисов/пробелов. */
export function normalizeCode(raw) {
  let s = String(raw || '').toUpperCase().replace(/[^0-9A-Z]/g, '');
  s = s.replace(/O/g, '0').replace(/[IL]/g, '1');
  if (!/^[0-9A-HJKMNP-TV-Z]{4,8}$/.test(s)) return '';
  return s;
}

export function validId(id) {
  return /^[0-9A-HJKMNP-TV-Z]{8}$/.test(id);
}

export function loadId() {
  try {
    let id = localStorage.getItem(ID_KEY) || '';
    id = id.toUpperCase();
    if (validId(id)) return id;
    id = randomCode(8);
    localStorage.setItem(ID_KEY, id);
    return id;
  } catch (_) {
    return randomCode(8);
  }
}

export function displayId(id) {
  return id && id.length === 8 ? id.slice(0, 4) + '-' + id.slice(4) : String(id || '');
}

/** Адрес релея из адреса страницы (?relay=ws://127.0.0.1:8787) или null. */
export function relayOverride() {
  try {
    const v = new URLSearchParams(location.search).get('relay');
    if (v && (v.startsWith('ws://') || v.startsWith('wss://'))) return v.replace(/\/+$/, '');
  } catch (_) {}
  return null;
}

export function relayBase() {
  return relayOverride() || RELAY_PRIMARY;
}

export function relayHttp(wsBase) {
  return wsBase.replace(/^wss:\/\//, 'https://').replace(/^ws:\/\//, 'http://');
}

export function inviteLink(room) {
  try {
    const u = new URL(location.href);
    u.search = '';
    u.hash = '';
    u.searchParams.set('room', room);
    return u.toString();
  } catch (_) {
    return '?room=' + room;
  }
}

// ---------------------------------------------------------------------------
// Кодирование сообщений (байт-в-байт как в net.rs / net_wasm.rs)
// ---------------------------------------------------------------------------

export const MSG = {
  SEED: 2, MOVE: 3, HASH: 4, PAUSE: 5, CHAT: 6, BYE: 8, CHAIN_END: 9,
  PROMO_FREE: 10, SYNC: 11, PING: 12, PICKED: 13, CLOCK: 14,
  REMATCH: 15, REMATCH_ACCEPT: 16, REMATCH_DECLINE: 17, REMATCH_START: 18,
  RESIGN: 19, DRAW_OFFER: 20, DRAW_ACCEPT: 21, DRAW_DECLINE: 22,
};

const KINDS = { q: 1, r: 2, b: 3, n: 4 };
const KIND_CHARS = ['', 'q', 'r', 'b', 'n'];

function sqByte(sq) {
  return sq[0] * 8 + sq[1];
}
function sqFromByte(b) {
  if (b === 0xff) return null;
  const f = Math.floor(b / 8), r = b % 8;
  return f < 8 && r < 8 ? [f, r] : null;
}

const enc = new TextEncoder();
const dec = new TextDecoder();

function textBytes(s, max = 300) {
  const b = enc.encode(String(s || ''));
  if (b.length <= max) return b;
  // не рвём UTF-8: отступаем до начала символа
  let end = max;
  while (end > 0 && (b[end] & 0xc0) === 0x80) end--;
  return b.subarray(0, end);
}

function withText(type, text) {
  const t = textBytes(text);
  const out = new Uint8Array(3 + t.length);
  out[0] = type;
  out[1] = t.length & 0xff;
  out[2] = (t.length >> 8) & 0xff;
  out.set(t, 3);
  return out;
}

export const encode = {
  seed(seed) {
    const out = new Uint8Array(9);
    out[0] = MSG.SEED;
    let v = BigInt(seed);
    for (let i = 0; i < 8; i++) {
      out[1 + i] = Number(v & 0xffn);
      v >>= 8n;
    }
    return out;
  },
  /** from/to/captured — [f,r] или null; promo — 'q'|'r'|'b'|'n'|null */
  move(from, to, captured, promo) {
    return new Uint8Array([
      MSG.MOVE, sqByte(from), sqByte(to),
      captured ? sqByte(captured) : 0xff,
      promo && KINDS[promo] ? KINDS[promo] : 0,
    ]);
  },
  hash(ply, hash) {
    const out = new Uint8Array(13);
    out[0] = MSG.HASH;
    out[1] = ply & 0xff; out[2] = (ply >> 8) & 0xff;
    out[3] = (ply >> 16) & 0xff; out[4] = (ply >> 24) & 0xff;
    let v = BigInt(hash);
    for (let i = 0; i < 8; i++) {
      out[5 + i] = Number(v & 0xffn);
      v >>= 8n;
    }
    return out;
  },
  pause(on) { return new Uint8Array([MSG.PAUSE, on ? 1 : 0]); },
  chat(text) { return withText(MSG.CHAT, text); },
  bye(reason) { return withText(MSG.BYE, reason); },
  chainEnd() { return new Uint8Array([MSG.CHAIN_END]); },
  promoFree(sq, kind) {
    return new Uint8Array([MSG.PROMO_FREE, sqByte(sq), KINDS[kind] || 1]);
  },
  sync(bytes) {
    const out = new Uint8Array(3 + bytes.length);
    out[0] = MSG.SYNC;
    out[1] = bytes.length & 0xff;
    out[2] = (bytes.length >> 8) & 0xff;
    out.set(bytes, 3);
    return out;
  },
  ping() { return new Uint8Array([MSG.PING]); },
  picked(sq) { return new Uint8Array([MSG.PICKED, sq ? sqByte(sq) : 0xff]); },
  clock(phase, phaseLeft10, moveLeft10) {
    const out = new Uint8Array(6);
    out[0] = MSG.CLOCK; out[1] = phase;
    out[2] = phaseLeft10 & 0xff; out[3] = (phaseLeft10 >> 8) & 0xff;
    out[4] = moveLeft10 & 0xff; out[5] = (moveLeft10 >> 8) & 0xff;
    return out;
  },
  rematch(swap) { return new Uint8Array([MSG.REMATCH, swap ? 1 : 0]); },
  rematchAccept(swap) { return new Uint8Array([MSG.REMATCH_ACCEPT, swap ? 1 : 0]); },
  rematchDecline() { return new Uint8Array([MSG.REMATCH_DECLINE]); },
  rematchStart(seed, hostBlack) {
    const out = new Uint8Array(10);
    out[0] = MSG.REMATCH_START;
    let v = BigInt(seed);
    for (let i = 0; i < 8; i++) {
      out[1 + i] = Number(v & 0xffn);
      v >>= 8n;
    }
    out[9] = hostBlack ? 1 : 0;
    return out;
  },
  resign() { return new Uint8Array([MSG.RESIGN]); },
  drawOffer() { return new Uint8Array([MSG.DRAW_OFFER]); },
  drawAccept() { return new Uint8Array([MSG.DRAW_ACCEPT]); },
  drawDecline() { return new Uint8Array([MSG.DRAW_DECLINE]); },
};

function readText(bytes, off) {
  if (bytes.length < off + 2) return null;
  const len = bytes[off] | (bytes[off + 1] << 8);
  if (bytes.length < off + 2 + len) return null;
  return { text: dec.decode(bytes.subarray(off + 2, off + 2 + len)), next: off + 2 + len };
}

/** Разбирает байты `OutMsg` в объект. null — неизвестный тип или битые поля. */
export function decodeMessage(bytes) {
  if (!bytes || bytes.length < 1) return null;
  const t = bytes[0];
  const rest = bytes.subarray(1);
  switch (t) {
    case MSG.SEED: {
      if (rest.length < 8) return null;
      let v = 0n;
      for (let i = 7; i >= 0; i--) v = (v << 8n) | BigInt(rest[i]);
      return { type: 'seed', seed: v };
    }
    case MSG.MOVE: {
      if (rest.length < 4) return null;
      const from = sqFromByte(rest[0]), to = sqFromByte(rest[1]);
      if (!from || !to) return null;
      return {
        type: 'move', from, to,
        captured: sqFromByte(rest[2]),
        promo: KIND_CHARS[rest[3]] || null,
      };
    }
    case MSG.HASH: {
      if (rest.length < 12) return null;
      let v = 0n;
      for (let i = 11; i >= 4; i--) v = (v << 8n) | BigInt(rest[i]);
      return { type: 'hash', hash: v };
    }
    case MSG.PAUSE: return rest.length === 1 ? { type: 'pause', on: rest[0] !== 0 } : null;
    case MSG.CHAT: {
      const r = readText(bytes, 1);
      return r ? { type: 'chat', text: r.text } : null;
    }
    case MSG.BYE: {
      const r = readText(bytes, 1);
      return { type: 'bye', reason: r ? r.text : '' };
    }
    case MSG.CHAIN_END: return { type: 'chain_end' };
    case MSG.PROMO_FREE: {
      if (rest.length !== 2) return null;
      const sq = sqFromByte(rest[0]);
      const kind = KIND_CHARS[rest[1]];
      return sq && kind ? { type: 'promo_free', sq, kind } : null;
    }
    case MSG.SYNC: {
      if (rest.length < 2) return null;
      const len = rest[0] | (rest[1] << 8);
      if (rest.length < 2 + len || len > 16384) return null;
      return { type: 'sync', data: rest.subarray(2, 2 + len) };
    }
    case MSG.PING: return { type: 'ping' };
    case MSG.PICKED: {
      if (rest.length < 1) return null;
      return { type: 'picked', sq: sqFromByte(rest[0]) };
    }
    case MSG.CLOCK: {
      if (rest.length < 5) return null;
      return {
        type: 'clock', phase: rest[0],
        phaseLeft: rest[1] | (rest[2] << 8),
        moveLeft: rest[3] | (rest[4] << 8),
      };
    }
    case MSG.REMATCH: return rest.length === 1 ? { type: 'rematch', swap: rest[0] !== 0 } : null;
    case MSG.REMATCH_ACCEPT: return rest.length === 1 ? { type: 'rematch_accept', swap: rest[0] !== 0 } : null;
    case MSG.REMATCH_DECLINE: return rest.length === 0 ? { type: 'rematch_decline' } : null;
    case MSG.REMATCH_START: {
      if (rest.length !== 9) return null;
      let v = 0n;
      for (let i = 7; i >= 0; i--) v = (v << 8n) | BigInt(rest[i]);
      return { type: 'rematch_start', seed: v, hostBlack: rest[8] !== 0 };
    }
    case MSG.RESIGN: return rest.length === 0 ? { type: 'resign' } : null;
    case MSG.DRAW_OFFER: return rest.length === 0 ? { type: 'draw_offer' } : null;
    case MSG.DRAW_ACCEPT: return rest.length === 0 ? { type: 'draw_accept' } : null;
    case MSG.DRAW_DECLINE: return rest.length === 0 ? { type: 'draw_decline' } : null;
    default:
      return null;
  }
}

// ---------------------------------------------------------------------------
// Приветствие (Greeting из net.rs)
// ---------------------------------------------------------------------------

export function encodeGreeting(id, rulesBytes, text, settingsFlags) {
  const t = textBytes(text, 300);
  const out = new Uint8Array(1 + 8 + 6 + 2 + t.length + 1);
  let o = 0;
  out[o++] = 2; // GREETING_VERSION
  for (let i = 0; i < 8; i++) out[o++] = id.charCodeAt(i) & 0x7f;
  for (let i = 0; i < 6; i++) out[o++] = rulesBytes[i] & 0xff;
  out[o++] = t.length & 0xff;
  out[o++] = (t.length >> 8) & 0xff;
  out.set(t, o);
  o += t.length;
  out[o++] = settingsFlags & 0xff;
  return out;
}

export function decodeGreeting(bytes) {
  if (!bytes || bytes.length < 17 || bytes[0] !== 2) return null;
  let id = '';
  for (let i = 1; i <= 8; i++) id += String.fromCharCode(bytes[i]);
  if (!/^[A-Z0-9]{8}$/.test(id)) return null;
  const rules = bytes.subarray(9, 15);
  const len = bytes[15] | (bytes[16] << 8);
  if (bytes.length < 17 + len) return null;
  const text = dec.decode(bytes.subarray(17, 17 + len));
  const settings = bytes.length > 17 + len ? bytes[17 + len] : 0;
  return { id, rules, text, settings };
}

// ---------------------------------------------------------------------------
// Транспорт: WebSocket до релея
// ---------------------------------------------------------------------------

/**
 * Обёртка над релеем: подключение к комнате, приветствия (hello), пересылка
 * сообщений игры. Повторные попытки при неудаче до welcome: первая — свой
 * домен, дальше — запасной workers.dev. После обрыва установленного сеанса
 * вызывается onDisconnected; переподключение — через reconnect().
 */
export class Relay {
  constructor(handlers) {
    this.h = handlers || {};
    this.ws = null;
    this.room = '';
    this.id = loadId();
    this.role = null;
    this.welcomed = false;
    this.want = false;
    this.attempts = 0;
    this.timer = null;
    this.failTimer = null;
    this.sendHelloOnReady = true;
  }

  _clearTimers() {
    if (this.timer) { clearTimeout(this.timer); this.timer = null; }
    if (this.failTimer) { clearTimeout(this.failTimer); this.failTimer = null; }
  }

  _baseForAttempt() {
    const ov = relayOverride();
    if (ov) return ov;
    return this.attempts === 0 ? RELAY_PRIMARY : RELAY_FALLBACK;
  }

  connect(room, { fresh = true } = {}) {
    this.room = room;
    this.want = true;
    if (fresh) this.attempts = 0;
    this.welcomed = false;
    this._clearTimers();
    this._open();
  }

  reconnect() {
    if (!this.room) return;
    this.want = true;
    // Если сокет ещё жив и сеанс установлен — переподключаться не нужно:
    // релей пришлёт ready, и приветствия обменяются заново.
    if (this.ws && this.ws.readyState === WebSocket.OPEN && this.welcomed) return;
    this.attempts = 0;
    this.welcomed = false;
    this._clearTimers();
    this._open();
  }

  _open() {
    const base = this._baseForAttempt();
    const url = `${base}/ws?room=${this.room}&id=${this.id}`;
    let ws;
    try { ws = new WebSocket(url); } catch (_) { this._scheduleRetry(); return; }
    this.ws = ws;
    this.welcomed = false;
    // Таймаут установления: не дождались welcome за 8 с — пробуем снова.
    this.failTimer = setTimeout(() => {
      if (this.ws === ws && !this.welcomed) {
        try { ws.close(); } catch (_) {}
      }
    }, 8000);
    ws.onmessage = (ev) => {
      if (this.ws !== ws) return;
      let m;
      try { m = JSON.parse(ev.data); } catch (_) { return; }
      if (!m || typeof m !== 'object') return;
      switch (m.t) {
        case 'welcome':
          this.welcomed = true;
          this.role = m.role;
          this.attempts = 0;
          if (this.failTimer) { clearTimeout(this.failTimer); this.failTimer = null; }
          if (this.h.onWelcome) this.h.onWelcome(m.role, !!m.peer, m.room || this.room);
          break;
        case 'ready':
          if (this.h.onReady) this.h.onReady();
          if (this.sendHelloOnReady && this.h.getHello) {
            const hello = this.h.getHello();
            if (hello) this.sendRaw({ t: 'hello', d: Array.from(hello) });
          }
          break;
        case 'hello': {
          const bytes = Array.isArray(m.d) ? Uint8Array.from(m.d) : null;
          if (bytes && this.h.onHello) this.h.onHello(bytes);
          break;
        }
        case 'msg': {
          const bytes = Array.isArray(m.d) ? Uint8Array.from(m.d) : null;
          if (bytes && this.h.onMessage) this.h.onMessage(bytes);
          break;
        }
        case 'peer_left':
          if (this.h.onPeerLeft) this.h.onPeerLeft();
          break;
        case 'full':
          this.want = false;
          if (this.h.onFull) this.h.onFull(m.reason || '');
          break;
        default:
          break;
      }
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      if (this.failTimer) { clearTimeout(this.failTimer); this.failTimer = null; }
      if (!this.want) return;
      if (!this.welcomed) { this._scheduleRetry(); return; }
      if (this.h.onDisconnected) this.h.onDisconnected();
    };
    ws.onerror = () => {};
  }

  _scheduleRetry() {
    if (!this.want) return;
    this.attempts += 1;
    if (this.attempts > 4) {
      this.want = false;
      if (this.h.onFailed) this.h.onFailed();
      return;
    }
    const wait = 500 + 400 * this.attempts;
    this._clearTimers();
    this.timer = setTimeout(() => {
      this.timer = null;
      if (this.want) this._open();
    }, wait);
  }

  sendRaw(obj) {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      try { this.ws.send(JSON.stringify(obj)); } catch (_) {}
    }
  }

  sendMsg(bytes) {
    if (!bytes) return;
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.sendRaw({ t: 'msg', d: Array.from(bytes) });
    }
  }

  /** Закрыть осознанно (без Disconnected). */
  close() {
    this.want = false;
    this._clearTimers();
    if (this.ws) {
      const ws = this.ws;
      this.ws = null;
      try { ws.close(); } catch (_) {}
    }
  }
}

/** Доступность релея (health-check): сначала основной домен, потом запасной. */
export async function relayOnline(timeoutMs = 4000) {
  const bases = relayOverride() ? [relayOverride()] : [RELAY_PRIMARY, RELAY_FALLBACK];
  for (const base of bases) {
    try {
      const ctrl = new AbortController();
      const t = setTimeout(() => ctrl.abort(), timeoutMs);
      const r = await fetch(relayHttp(base) + '/', { signal: ctrl.signal, cache: 'no-store' });
      clearTimeout(t);
      if (r.ok) return true;
    } catch (_) {}
  }
  return false;
}

/** Страна IP через наш Worker `/geo` (для языка по умолчанию). */
export async function fetchCountry(timeoutMs = 6000) {
  const bases = relayOverride() ? [relayOverride()] : [RELAY_PRIMARY, RELAY_FALLBACK];
  for (const base of bases) {
    try {
      const ctrl = new AbortController();
      const t = setTimeout(() => ctrl.abort(), timeoutMs);
      const r = await fetch(relayHttp(base) + '/geo', { signal: ctrl.signal, cache: 'no-store' });
      clearTimeout(t);
      if (r.ok) {
        const j = await r.json();
        if (j && typeof j.country === 'string') return j.country.toUpperCase();
      }
    } catch (_) {}
  }
  return '';
}

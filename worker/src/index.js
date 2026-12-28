// ShatMat relay: Worker + Durable Object «комната по коду».
//
// Браузер (или десктоп) открывает WebSocket:
//   wss://<worker>/ws?room=ABC234&id=XXXXXXXX
// где room — код комнаты (4–8 символов Crockford base32), id — сетевой ID
// игрока (8 символов того же алфавита, как в десктопной версии).
//
// Протокол (JSON-текст, бинарные сообщения игры — массив байтов 0..255):
//   сервер → клиент:
//     {"t":"welcome","role":"host"|"joiner","room":...,"id":...,"peer":bool}
//     {"t":"ready"}                 — оба места заняты, можно слать приветствие
//     {"t":"hello","d":[...]}       — приветствие соперника (байты формата desktop)
//     {"t":"msg","d":[...]}         — сообщение игры (OutMsg из net.rs)
//     {"t":"peer_left"}             — соперник пропал (связь), можно переподключиться
//     {"t":"full","reason":...}     — мест нет / комната занята
//     {"t":"pong"}
//   клиент → сервер:
//     {"t":"hello","d":[...]}       — своё приветствие (Greeting из net.rs)
//     {"t":"msg","d":[...]}         — сообщение игры
//     {"t":"ping"}
//
// Сервер — простой релей: он не разбирает сообщения игры, только следит за
// местами host/joiner, пересылает приветствия и сообщения второму игроку и
// сообщает о потере связи. Сами правила и проверка ходов — на клиентах
// (как и в LAN-режиме десктопа). Повторное подключение с тем же id садится
// на своё прежнее место в течение GRACE_MS, новый игрок с другим id в это
// время комнату занять не может.

const ROOM_RE = /^[0-9A-HJKMNP-TV-Z]{4,8}$/;
const ID_RE = /^[0-9A-HJKMNP-TV-Z]{8}$/;
const GRACE_MS = 45_000;
const MAX_BYTES = 4096;
const MAX_TEXT_LEN = 4096;

/** Приводит код/ID к алфавиту протокола: регистр, O→0, I/L→1, без дефисов. */
function normalize(value) {
  return String(value || "")
    .toUpperCase()
    .replace(/O/g, "0")
    .replace(/[IL]/g, "1")
    .replace(/[^0-9A-Z]/g, "");
}

function validBytes(d) {
  if (!Array.isArray(d) || d.length < 1 || d.length > MAX_BYTES) return false;
  for (const b of d) {
    if (!Number.isInteger(b) || b < 0 || b > 255) return false;
  }
  return true;
}

const json = (obj, status = 200) =>
  new Response(JSON.stringify(obj), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "access-control-allow-origin": "*",
      "cache-control": "no-store",
    },
  });

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/" || url.pathname === "/health") {
      return json({ ok: true, service: "shatmat-relay", room: "ws?room=CODE&id=XXXXXXXX" });
    }
    // Страна посетителя по данным Cloudflare (для языка web-версии по умолчанию).
    // Ничего не храним: только двухбуквенный код страны в ответе.
    if (url.pathname === "/geo") {
      return json({ country: (request.cf && request.cf.country) || "" });
    }
    if (url.pathname !== "/ws") {
      return json({ ok: false, error: "not found" }, 404);
    }
    const room = normalize(url.searchParams.get("room"));
    const id = normalize(url.searchParams.get("id"));
    if (!ROOM_RE.test(room)) {
      return json({ ok: false, error: "bad room code" }, 400);
    }
    if (!ID_RE.test(id)) {
      return json({ ok: false, error: "bad player id" }, 400);
    }
    const target = new URL(url.toString());
    target.searchParams.set("room", room);
    target.searchParams.set("id", id);
    const stub = env.ROOM.getByName(room);
    return stub.fetch(new Request(target.toString(), request));
  },
};

const ROLE_OTHER = { host: "joiner", joiner: "host" };

export class Room {
  constructor(state, env) {
    this.state = state;
    this.env = env;
    // Очередь операций с местами: fetch и webSocketClose не должны
    // перемешиваться на await-ах записи в storage.
    this.lock = Promise.resolve();
    this.seats = { host: null, joiner: null };
    state.blockConcurrencyWhile(async () => {
      const saved = await state.storage.get("seats");
      if (saved && typeof saved === "object") {
        this.seats = {
          host: saved.host || null,
          joiner: saved.joiner || null,
        };
      }
    });
  }

  locked(fn) {
    const run = this.lock.then(fn, fn);
    this.lock = run.catch(() => {});
    return run;
  }

  async save() {
    await this.state.storage.put("seats", this.seats);
  }

  /** Активное (не «заменённое» и не закрытое) соединение места. */
  liveSocket(role) {
    const seat = this.seats[role];
    if (!seat || !seat.conn) return null;
    for (const ws of this.state.getWebSockets(role)) {
      try {
        const a = ws.deserializeAttachment();
        if (a && a.conn === seat.conn) return ws;
      } catch (_) {
        // сокет уже без вложения — пропускаем
      }
    }
    return null;
  }

  sendTo(role, text) {
    const ws = this.liveSocket(role);
    if (!ws) return false;
    try {
      ws.send(text);
      return true;
    } catch (_) {
      return false;
    }
  }

  /** Занято ли место (с учётом того, что прежний игрок может вернуться). */
  seatBusy(seat) {
    if (!seat) return false;
    if (seat.conn && this.liveSocket(seat.id === this.seats.host?.id ? "host" : "joiner")) return true;
    if (seat.closedAt && Date.now() - seat.closedAt < GRACE_MS) return true;
    return false;
  }

  async fetch(request) {
    const url = new URL(request.url);
    const room = url.searchParams.get("room");
    const id = url.searchParams.get("id");
    const upgrade = (request.headers.get("Upgrade") || "").toLowerCase();
    if (upgrade !== "websocket") {
      const host = this.liveSocket("host");
      const joiner = this.liveSocket("joiner");
      return json({
        ok: true,
        room,
        host: !!this.seats.host,
        joiner: !!this.seats.joiner,
        online: (host ? 1 : 0) + (joiner ? 1 : 0),
      });
    }
    return this.locked(async () => {
      const seats = this.seats;
      const now = Date.now();
      let role = seats.host && seats.host.id === id ? "host" : null;
      if (!role && seats.joiner && seats.joiner.id === id) role = "joiner";
      if (!role) {
        // Новый игрок: ищем свободное место. Место, освобождённое меньше
        // GRACE_MS назад, держим за прежним id — вдруг он вернётся.
        const free = (s) =>
          !s || (!this.liveSocket(s === seats.host ? "host" : "joiner") &&
            (!s.closedAt || now - s.closedAt >= GRACE_MS));
        if (free(seats.host)) role = "host";
        else if (free(seats.joiner)) role = "joiner";
        else {
          const pair = new WebSocketPair();
          const [client, server] = Object.values(pair);
          this.state.acceptWebSocket(server, ["rejected"]);
          server.send(JSON.stringify({ t: "full", reason: "room is full" }));
          // Закрываем через alarm, а не сразу: close в том же тике после
          // accept может оборвать кадр с сообщением full. В alarm() сокеты
          // с тегом "rejected" получают код 4001.
          const alarm = await this.state.storage.getAlarm();
          const at = Date.now() + 500;
          if (alarm == null || alarm > at) {
            await this.state.storage.setAlarm(at);
          }
          return new Response(null, { status: 101, webSocket: client });
        }
      }
      const conn = crypto.randomUUID().slice(0, 12);
      // Старое соединение этого же игрока (переподключение/вторая вкладка):
      // закрываем, чтобы оно не получало сообщения. Его webSocketClose
      // увидит, что conn уже не текущий, и ничего не тронет.
      for (const ws of this.state.getWebSockets(role)) {
        try {
          const a = ws.deserializeAttachment();
          if (a && a.id === id && a.conn !== conn) {
            try {
              ws.close(4000, "replaced");
            } catch (_) {}
          }
        } catch (_) {}
      }
      const pair = new WebSocketPair();
      const [client, server] = Object.values(pair);
      this.state.acceptWebSocket(server, [role]);
      server.serializeAttachment({ id, role, conn });
      seats[role] = { id, conn, closedAt: null, bye: false };
      await this.save();
      const other = ROLE_OTHER[role];
      const peer = this.liveSocket(other);
      try {
        server.send(JSON.stringify({ t: "welcome", role, room, id, peer: !!peer }));
      } catch (_) {}
      if (peer) {
        // Оба на месте: приветствия шлют обе стороны заново — так
        // восстанавливается и обычный вход, и реконнект.
        this.sendTo(other, JSON.stringify({ t: "ready" }));
        try {
          server.send(JSON.stringify({ t: "ready" }));
        } catch (_) {}
      }
      return new Response(null, { status: 101, webSocket: client });
    });
  }

  async webSocketMessage(ws, message) {
    let a;
    try {
      a = ws.deserializeAttachment();
    } catch (_) {
      return;
    }
    if (!a || a.role === "rejected") return;
    const { role, id, conn } = a;
    const seat = this.seats[role];
    if (!seat || seat.id !== id || seat.conn !== conn) return; // устаревший сокет
    let m;
    try {
      m = JSON.parse(typeof message === "string" ? message : new TextDecoder().decode(message));
    } catch (_) {
      return;
    }
    if (!m || typeof m !== "object") return;
    const other = ROLE_OTHER[role];
    if (m.t === "hello") {
      if (!validBytes(m.d)) return;
      this.sendTo(other, JSON.stringify({ t: "hello", d: m.d }));
      return;
    }
    if (m.t === "msg") {
      if (!validBytes(m.d)) return;
      // Байт 8 — Bye из net.rs: игрок прощается осознанно. Запоминаем, чтобы
      // при закрытии сокета не слать сопернику «пропал» (он уже получил Bye).
      if (m.d[0] === 8) {
        await this.locked(async () => {
          const cur = this.seats[role];
          if (cur && cur.id === id && cur.conn === conn) {
            cur.bye = true;
            await this.save();
          }
        });
      }
      this.sendTo(other, JSON.stringify({ t: "msg", d: m.d }));
      return;
    }
    if (m.t === "ping") {
      try {
        ws.send(JSON.stringify({ t: "pong" }));
      } catch (_) {}
      return;
    }
  }

  async webSocketClose(ws, code, reason, wasClean) {
    let a;
    try {
      a = ws.deserializeAttachment();
    } catch (_) {
      return;
    }
    if (!a || a.role === "rejected") return;
    const { role, id, conn } = a;
    await this.locked(async () => {
      const seat = this.seats[role];
      if (!seat || seat.id !== id || seat.conn !== conn) return; // заменён/устарел
      seat.closedAt = Date.now();
      const bye = !!seat.bye;
      await this.save();
      if (!bye) {
        // Внезапная потеря связи: даём сопернику шанс на восстановление.
        this.sendTo(ROLE_OTHER[role], JSON.stringify({ t: "peer_left" }));
      }
      // Освободить место, если игрок не вернётся.
      const alarm = await this.state.storage.getAlarm();
      const at = Date.now() + GRACE_MS + 1000;
      if (alarm == null || alarm > at) {
        await this.state.storage.setAlarm(at);
      }
    });
  }

  async alarm() {
    await this.locked(async () => {
      for (const ws of this.state.getWebSockets("rejected")) {
        try {
          ws.close(4001, "full");
        } catch (_) {}
      }
      const now = Date.now();
      let changed = false;
      for (const role of ["host", "joiner"]) {
        const seat = this.seats[role];
        if (!seat) continue;
        if (this.liveSocket(role)) continue;
        if (!seat.closedAt || now - seat.closedAt >= GRACE_MS) {
          this.seats[role] = null;
          changed = true;
        }
      }
      if (changed) await this.save();
      // Если кто-то ещё сидит в одиночестве, продлеваем уборку.
      if (this.liveSocket("host") || this.liveSocket("joiner")) {
        await this.state.storage.setAlarm(Date.now() + GRACE_MS + 1000);
      }
    });
  }
}

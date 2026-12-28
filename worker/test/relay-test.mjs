// Проверка релея ShatMat без браузера: два WebSocket-клиента (host/joiner)
// против локального `wrangler dev` (по умолчанию http://127.0.0.1:8787).
//
// Запуск: cd worker && node test/relay-test.mjs [ws-url]
// Коды игры не разбираются — проверяются места, приветствия, пересылка
// байтовых сообщений, обрыв/реконнект и отказ третьему игроку.

const BASE = (process.argv[2] || "http://127.0.0.1:8787").replace(/\/$/, "");
const WS_BASE = BASE.replace(/^http/, "ws");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

class Client {
  constructor(name, room, id) {
    this.name = name;
    this.room = room;
    this.id = id;
    this.inbox = [];
    this.ws = null;
    this.closed = null;
  }
  async connect() {
    // Канал бывает нестабильным (DPI/фильтры): до 4 попыток открыть сокет.
    for (let attempt = 0; attempt < 4; attempt++) {
      try {
        await this._connectOnce();
        return;
      } catch (e) {
        this.inbox = [];
        this.closed = null;
        if (attempt === 3) throw e;
        await sleep(600 + 300 * attempt);
      }
    }
  }
  async _connectOnce() {
    this.ws = new WebSocket(`${WS_BASE}/ws?room=${this.room}&id=${this.id}`);
    this.ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      this.inbox.push(msg);
    };
    this.ws.onclose = (ev) => {
      this.closed = ev.code;
    };
    await new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error(`${this.name}: connect timeout`)), 8000);
      this.ws.onopen = () => {
        clearTimeout(t);
        resolve();
      };
      this.ws.onerror = () => {
        clearTimeout(t);
        reject(new Error(`${this.name}: ws error`));
      };
    });
  }
  send(obj) {
    this.ws.send(JSON.stringify(obj));
  }
  async wait(type, timeout = 5000, pred = () => true) {
    const end = Date.now() + timeout;
    while (Date.now() < end) {
      const i = this.inbox.findIndex((m) => m.t === type && pred(m));
      if (i >= 0) return this.inbox.splice(i, 1)[0];
      await sleep(25);
    }
    throw new Error(
      `${this.name}: не дождались ${type}; inbox=${JSON.stringify(this.inbox)} closed=${this.closed}`
    );
  }
  take(type) {
    const i = this.inbox.findIndex((m) => m.t === type);
    return i >= 0 ? this.inbox.splice(i, 1)[0] : null;
  }
  close() {
    try {
      this.ws.close();
    } catch (_) {}
  }
}

let ok = 0;
function check(cond, what) {
  if (!cond) throw new Error(`ПРОВАЛ: ${what}`);
  ok++;
  console.log(`  ok ${ok}: ${what}`);
}

const room = "T" + Math.random().toString(36).slice(2, 7).toUpperCase().replace(/[ILOU]/g, "X");
const idA = "AAAAAA02";
const idB = "BBBBBB02";
const idC = "CCCCCC02";

console.log("health:", BASE);
const h = await (await fetch(`${BASE}/`)).json();
check(h.ok && h.service === "shatmat-relay", "health отвечает");
const bad = await fetch(`${BASE}/ws?room=!!&id=zz`);
check(bad.status === 400, "плохой код комнаты отвергнут (400)");

// --- 1. Хост ждёт ---
const host = new Client("host", room, idA);
await host.connect();
let w = await host.wait("welcome");
check(w.role === "host" && w.room === room && w.id === idA, "первый игрок — host");
check(w.peer === false, "хост видит, что соперника ещё нет");
check(!host.take("ready"), "до гостя ready нет");

// --- 2. Гость входит, оба получают ready ---
const guest = new Client("guest", room, idB);
await guest.connect();
let wg = await guest.wait("welcome");
check(wg.role === "joiner", "второй игрок — joiner");
check(wg.peer === true, "гость видит хоста");
await host.wait("ready", 2000);
await guest.wait("ready", 2000);
check(true, "ready пришёл обоим");

// --- 3. Приветствия и сообщения ---
host.send({ t: "hello", d: [2, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 0, 0, 0, 0, 0] });
const gh = await guest.wait("hello");
check(JSON.stringify(gh.d) === JSON.stringify([2, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 0, 0, 0, 0, 0]), "гость получил hello хоста байт-в-байт");
guest.send({ t: "hello", d: [2, 9, 9, 9, 9, 9, 9, 9, 9, 1, 2, 3, 4, 5, 6, 0, 0] });
const hh = await host.wait("hello");
check(hh.d[1] === 9 && hh.d[9] === 1, "хост получил hello гостя");

const sync = [11, 3, 0, 1, 2, 3, 4];
host.send({ t: "msg", d: sync });
const gm = await guest.wait("msg");
check(JSON.stringify(gm.d) === JSON.stringify(sync), "сообщение хоста дошло до гостя");
guest.send({ t: "msg", d: [3, 12, 20, 255, 0] });
const hm = await host.wait("msg");
check(hm.d[0] === 3 && hm.d[1] === 12, "сообщение гостя дошло до хоста");

// --- 4. Третий игрок получает отказ ---
const third = new Client("third", room, idC);
await third.connect();
const full = await third.wait("full", 3000);
check(full.t === "full", "третьему игроку отказано (full)");
// Код 4001 — best-effort (alarm в DO); клиент в любом случае закрывает
// сокет сам, получив full. Проверяем, что код либо 4001, либо сокет ещё открыт.
await sleep(300);
check(third.closed == null || third.closed === 4001, `сокет третьего закрыт/открыт (код ${third.closed})`);

// --- 5. Обрыв гостя: хост получает peer_left ---
// Обрыв без Bye: релей считает это потерей связи (код 1006 отправить нельзя —
// закрываем обычно, но без прощального сообщения).
guest.ws.close();
const left = await host.wait("peer_left", 3000);
check(left.t === "peer_left", "хост получил peer_left при обрыве гостя");

// --- 6. Гость возвращается с тем же id ---
const guest2 = new Client("guest2", room, idB);
await guest2.connect();
let wg2 = await guest2.wait("welcome");
check(wg2.role === "joiner", "переподключение с тем же id садится на место joiner");
await host.wait("ready", 2000);
await guest2.wait("ready", 2000);
check(true, "ready пришёл обоим после реконнекта");
host.send({ t: "hello", d: [2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0] });
const gh2 = await guest2.wait("hello");
check(gh2.d[1] === 1, "после реконнекта hello снова доставлен");
guest2.send({ t: "hello", d: [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 0, 0] });
await host.wait("hello", 2000);
check(true, "хост получил hello вернувшегося гостя");

// --- 7. Гость прощается (Bye, тип 8): хост получает msg, но не peer_left ---
guest2.send({ t: "msg", d: [8, 0, 0] });
const bye = await host.wait("msg", 2000);
check(bye.d[0] === 8, "хост получил Bye");
guest2.close();
await sleep(800);
check(!host.take("peer_left"), "после осознанного Bye peer_left не приходит");

// --- 8. Второй игрок с ДРУГИМ id не может занять освобождённое место ---
const other = new Client("other", room, "DDDDDD02");
await other.connect();
const full2 = await other.wait("full", 3000);
check(full2.t === "full", "место гостя держится за прежним id (другому — full)");
await sleep(300);
check(other.closed == null || other.closed === 4001, `сокет другого закрыт/открыт (код ${other.closed})`);

// --- 9. Хост уходит без Bye → гость (если бы был) получил бы peer_left ---
host.close();
await sleep(400);

// --- 10. Возврат хоста и вход нового гостя ---
const host2 = new Client("host2", room, idA);
await host2.connect();
let wh2 = await host2.wait("welcome");
check(wh2.role === "host" && wh2.peer === false, "хост вернулся на своё место");

console.log(`\nВСЕ ПРОВЕРКИ ПРОЙДЕНЫ: ${ok}`);
process.exit(0);

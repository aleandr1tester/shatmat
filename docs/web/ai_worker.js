// Web Worker для ИИ ShatMat (wasm): считает ход в отдельном потоке,
// чтобы интерфейс не замирал на «Эксперте» и длинных шашечных позициях.
//
// Сообщение из главного потока: [id, difficulty, seedLo, seedHi, budgetMs, state(Uint8Array)]
// Ответ: [id] — хода нет/ошибка; иначе [id, fx, fy, tx, ty, cx, cy, seedLo, seedHi].
import init, { ai_move } from "./pkg/ai_worker.js?v=eb3a1aba";

const ready = init();

self.onmessage = async (e) => {
  const d = e.data;
  const id = d && d[0];
  try {
    await ready;
    const res = ai_move(d[5], d[1], d[2], d[3], d[4]);
    if (!res) {
      self.postMessage([id]);
      return;
    }
    self.postMessage([id, ...String(res).split(",").map(Number)]);
  } catch (err) {
    self.postMessage([id]);
  }
};

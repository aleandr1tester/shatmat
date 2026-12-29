// Звук и музыка DOM-версии (WebAudio). Файлы — в ./audio/ (встроенные звуки:
// ход/взятие — новые CC0-записи, сумерки/победа — синтезированные; тема —
// music/-theme.wav, лицензия проекта). По умолчанию: звук вкл (21%), музыка выкл.

const FILES = {
  move: 'audio/move.wav',
  capture: 'audio/capture.wav',
  twilight: 'audio/twilight.mp3',
  win: 'audio/win.wav',
  theme: 'audio/theme.wav',
};

export class Sound {
  constructor() {
    this.ctx = null;
    this.bufs = {};
    this.loading = false;
    this.unlocked = false;
    this.enabled = true;
    this.vol = 21;
    this.musicOn = false;
    this.musicVol = 12;
    this.musicSrc = null;
    this.musicGain = null;
  }

  _ctx() {
    if (!this.ctx) {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) return null;
      try { this.ctx = new AC(); } catch (_) { return null; }
    }
    return this.ctx;
  }

  /** Вызывать из пользовательского жеста (клик/тап): будит контекст и грузит звуки. */
  async unlock() {
    const cx = this._ctx();
    if (!cx) return;
    try { if (cx.state === 'suspended') await cx.resume(); } catch (_) {}
    this.unlocked = true;
    if (!this.loading) { this.loading = true; this._loadAll(); }
    if (this.musicOn) this._startMusic();
  }

  async _loadAll() {
    const cx = this._ctx();
    if (!cx) return;
    for (const [name, url] of Object.entries(FILES)) {
      if (this.bufs[name]) continue;
      try {
        const r = await fetch(url);
        if (!r.ok) throw new Error('HTTP ' + r.status);
        const ab = await r.arrayBuffer();
        const buf = await cx.decodeAudioData(ab);
        this.bufs[name] = buf;
        if (name === 'theme' && this.musicOn) this._startMusic();
      } catch (_) {
        // Нет файла/кодека — молча пропускаем: игра без звука важнее падения.
      }
    }
  }

  play(name) {
    if (!this.enabled) return;
    const cx = this._ctx();
    if (!cx) return;
    const buf = this.bufs[name];
    if (!buf) return;
    try {
      if (cx.state === 'suspended') cx.resume();
      const src = cx.createBufferSource();
      src.buffer = buf;
      const gain = cx.createGain();
      gain.gain.value = Math.max(0, Math.min(1, this.vol / 100));
      src.connect(gain);
      gain.connect(cx.destination);
      src.start();
    } catch (_) {}
  }

  _startMusic() {
    const cx = this._ctx();
    if (!cx) return;
    if (!this.musicOn || !this.unlocked) return;
    if (this.musicSrc) return;
    const buf = this.bufs.theme;
    if (!buf) return; // догрузится — _loadAll вызовет ещё раз
    try {
      if (cx.state === 'suspended') cx.resume();
      const src = cx.createBufferSource();
      src.buffer = buf;
      src.loop = true;
      const gain = cx.createGain();
      gain.gain.value = Math.max(0, Math.min(1, this.musicVol / 100));
      src.connect(gain);
      gain.connect(cx.destination);
      src.start();
      this.musicSrc = src;
      this.musicGain = gain;
    } catch (_) {}
  }

  _stopMusic() {
    if (this.musicSrc) {
      try { this.musicSrc.stop(); } catch (_) {}
      try { this.musicSrc.disconnect(); } catch (_) {}
      this.musicSrc = null;
    }
    if (this.musicGain) {
      try { this.musicGain.disconnect(); } catch (_) {}
      this.musicGain = null;
    }
  }

  setSound(on, vol) {
    this.enabled = !!on;
    this.vol = Math.max(0, Math.min(100, Number(vol) || 0));
  }

  setMusic(on, vol) {
    this.musicOn = !!on;
    this.musicVol = Math.max(0, Math.min(100, Number(vol) || 0));
    if (this.musicGain) this.musicGain.gain.value = Math.max(0, Math.min(1, this.musicVol / 100));
    if (this.musicOn) {
      this._startMusic();
    } else {
      this._stopMusic();
    }
  }
}

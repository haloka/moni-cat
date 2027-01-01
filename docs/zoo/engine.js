// 规则引擎：不画画、不联网，所有距离按 1600×900 的共用场地算。页面和无头测试用同一份。
const FIELD = { w: 1600, h: 900, r: 34 };
const RULE = {
  hp: 100, mp: 100, mpRegen: 8, hpRegen: 5,
  calm: 6,            // 多久没挨打才开始回血
  rest: 8,            // 多久没动、没挨打就算休战，打不到
  ko: 5, safe: 3, back: 0.6, backMp: 50,   // 晕倒回来时剩几成血
  ramMin: 350, ramGap: 1.2, ramLow: 5, ramHigh: 12, ramMp: 10,
  dmg: 1, speed: 900, accel: 3600, stop: 74,
  shots: [
    { name: '弹幕', hold: 0, mp: 20, n: 5, arc: 0.6, speed: 620, dmg: 3, r: 11, life: 1.6, max: 5, turn: 0 },
    { name: '花环', hold: 1, mp: 80, n: 24, arc: Math.PI * 2, speed: 330, dmg: 3, r: 12, life: 2.6, max: 5, turn: 0.45 },
  ],
  slow: 0.2, tapGap: 0.25,                 // 按住这么久猫才停下瞄准；两次单击至少隔这么久
  maxBullets: 300,
  fishOn: true, fishEvery: 12, fishMax: 2, fishHp: 20,   // 小鱼干：多久掉一条、场上最多几条、回多少血
  assist: 20,                              // 对倒下的那只打掉这么多血，才算助攻
  xp: { ko: 20, assist: 8, out: 5, match: 15, win: 20, first: 30, crown: 15 },
};
/** 从第 lv 级升到下一级要多少经验；级别只换称号和外观，不加战斗力。 */
const nextXp = (lv) => 60 + lv * 40;
function levelOf(xp) { let lv = 1; while (lv < 30 && xp >= nextXp(lv)) { xp -= nextXp(lv); lv++; } return { lv, xp: lv === 30 ? 0 : xp, need: lv === 30 ? 0 : nextXp(lv) }; }
const TITLES = [[1, '幼崽'], [5, '捣蛋鬼'], [10, '小霸王'], [15, '扛把子'], [20, '山大王'], [30, '园长']];
const titleOf = (lv) => TITLES.findLast((t) => lv >= t[0])[1];
function random(seed) {
  let a = seed >>> 0;
  return () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
class World {
  constructor(seed, rule) { this.rule = rule; this.rnd = random(seed); this.pets = []; this.bullets = []; this.events = []; this.t = 0; this.cast = 0; this.pair = new Map(); this.fish = []; this.fishAt = 6; }
  add(p) {
    const pet = { name: '', skin: 0, color: '#fff', fight: true, bot: true, x: 800, y: 450, vx: 0, vy: 0, kx: 0, ky: 0, right: true,
      hp: this.rule.hp, mp: this.rule.mp, ko: 0, safe: 0, stun: 0, charge: -1, shotAt: -9, winAt: -9, hurtAt: -99, movedAt: 0, rest: false, run: 0, lunge: false,
      kos: 0, outs: 0, assists: 0, streak: 0, best: 0, ram: 0, shot: 0, taken: 0, bonus: 0, crown: false, lv: 1, from: new Map(), hits: new Map(), plan: null, ...p };
    pet.cx = pet.x; pet.cy = pet.y; this.pets.push(pet); return pet;
  }
  canAct(p) { return p.fight && p.ko <= 0 && p.stun <= 0; }
  canHurt(p) { return p.fight && p.ko <= 0 && p.safe <= 0 && !p.rest; }
  press(p) { if (this.canAct(p) && p.charge < 0 && this.t - p.shotAt >= this.rule.tapGap) { p.charge = 0; p.movedAt = this.t; } }
  /** 按住这么久、有这么多蓝，能放出哪一招。 */
  shotFor(hold, mp) { return this.rule.shots.findLast((s) => hold >= s.hold && mp >= s.mp) ?? null; }
  release(p) {
    if (p.charge < 0) return null;
    const s = this.shotFor(p.charge, p.mp); p.charge = -1;
    if (!s || !this.canAct(p)) return null;
    p.mp -= s.mp; p.shotAt = this.t; p.safe = 0; const cast = ++this.cast;
    const aim = Math.atan2(p.cy - p.y, p.cx - p.x); p.right = Math.cos(aim) >= 0;
    for (let i = 0; i < s.n; i++) {
      const a = s.n === 1 ? aim : s.arc > 6 ? aim + (i / s.n) * s.arc : aim + (i / (s.n - 1) - 0.5) * s.arc;
      this.bullets.push({ cast, by: p, s, a, x: p.x + Math.cos(a) * 30, y: p.y + Math.sin(a) * 30, left: s.life });
    }
    if (this.bullets.length > this.rule.maxBullets) this.bullets.splice(0, this.bullets.length - this.rule.maxBullets);
    this.events.push({ type: 'shot', x: p.x, y: p.y, by: p }); return s;
  }
  hurt(p, n, by, from) {
    const d = Math.max(1, Math.round(n * this.rule.dmg)); p.hp = Math.max(0, p.hp - d); p.hurtAt = this.t; p.taken += d; by[from] += d; p.from.set(by, (p.from.get(by) ?? 0) + d);
    this.events.push({ type: 'hit', x: p.x, y: p.y, n: d, who: p, kind: from });
    if (p.hp > 0) return;
    p.ko = this.rule.ko; p.charge = -1; p.stun = 0; by.kos++; by.best = Math.max(by.best, ++by.streak); p.outs++; p.streak = 0;
    for (const [q, sum] of p.from) if (q !== by && sum >= this.rule.assist) q.assists++;
    if (p.crown) by.bonus += this.rule.xp.crown;
    p.from.clear(); by.winAt = this.t;
    this.events.push({ type: 'ko', x: p.x, y: p.y, who: p, by });
  }
  step(dt) {
    const R = this.rule; this.t += dt;
    for (const p of this.pets) {
      if (p.bot) think(this, p);
      if (p.ko > 0) { p.ko -= dt; if (p.ko <= 0) { p.ko = 0; p.hp = Math.round(R.hp * R.back); p.mp = Math.max(p.mp, R.backMp); p.safe = R.safe; p.movedAt = this.t; } }
      p.safe = Math.max(0, p.safe - dt); p.stun = Math.max(0, p.stun - dt);
      if (p.charge >= 0) p.charge += dt;
      p.mp = Math.min(R.mp, p.mp + R.mpRegen * dt);
      if (p.ko <= 0 && this.t - p.hurtAt > R.calm) p.hp = Math.min(R.hp, p.hp + R.hpRegen * dt);
      const dx = p.cx - p.x, dy = p.cy - p.y, far = Math.hypot(dx, dy);
      const go = p.ko <= 0 && p.stun <= 0 && p.charge < R.slow && far > R.stop;
      const want = go ? clamp((far - R.stop) * 4 + 80, 80, R.speed) : 0;
      const wx = go ? (dx / far) * want : 0, wy = go ? (dy / far) * want : 0;
      const ax = wx - p.vx, ay = wy - p.vy, al = Math.hypot(ax, ay), k = al > 0 ? Math.min(1, (R.accel * dt) / al) : 0;
      p.vx += ax * k; p.vy += ay * k;
      const slow = Math.exp(-6 * dt); p.kx *= slow; p.ky *= slow;
      p.x = clamp(p.x + (p.vx + p.kx) * dt, FIELD.r, FIELD.w - FIELD.r); p.y = clamp(p.y + (p.vy + p.ky) * dt, FIELD.r, FIELD.h - FIELD.r);
      const v = Math.hypot(p.vx, p.vy); p.run += v * dt; if (Math.abs(p.vx) > 40) p.right = p.vx > 0; else if (p.charge >= 0) p.right = dx >= 0;
      if (v > 30) p.movedAt = this.t;
      p.rest = this.t - p.movedAt > R.rest && this.t - p.hurtAt > R.calm && p.charge < 0 && p.ko <= 0;
      p.lunge = false;
    }
    this.collide(); this.fly(dt); this.feed();
  }
  feed() {
    const R = this.rule;
    if (this.t >= this.fishAt) { this.fishAt = this.t + R.fishEvery; if (R.fishOn && this.fish.length < R.fishMax) this.fish.push({ x: 150 + this.rnd() * 1300, y: 150 + this.rnd() * 560, at: this.t }); }
    this.fish = this.fish.filter((f) => {
      const p = this.pets.find((q) => q.fight && q.ko <= 0 && q.hp < R.hp && Math.hypot(q.x - f.x, q.y - f.y) < FIELD.r + 22);
      if (!p) return true;
      p.hp = Math.min(R.hp, p.hp + R.fishHp); this.events.push({ type: 'eat', x: f.x, y: f.y, who: p }); return false;
    });
  }
  rank() { return [...this.pets].sort((a, b) => b.fight - a.fight || b.kos - a.kos || a.outs - b.outs || b.ram + b.shot - a.ram - a.shot); }
  /** 一局结束时每人拿多少经验。 */
  earned(p) { const x = this.rule.xp; if (!p.fight) return 0; return x.match + p.kos * x.ko + p.assists * x.assist + p.outs * x.out + p.bonus + (this.rank()[0] === p && p.kos > 0 ? x.win : 0); }
  collide() {
    const R = this.rule, L = this.pets;
    for (let i = 0; i < L.length; i++) for (let j = i + 1; j < L.length; j++) {
      const a = L[i], b = L[j], dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy) || 0.01, nx = dx / d, ny = dy / d;
      const va = a.vx * nx + a.vy * ny, vb = -(b.vx * nx + b.vy * ny);
      if (d < 150 && a.fight && b.fight) { if (va > R.ramMin && b.ko <= 0) a.lunge = true; if (vb > R.ramMin && a.ko <= 0) b.lunge = true; }
      if (d >= FIELD.r * 2 || a.ko > 0 || b.ko > 0) continue;
      const key = i * 100 + j, last = this.pair.get(key) ?? -9, push = (FIELD.r * 2 - d) / 2;
      a.x = clamp(a.x - nx * push, FIELD.r, FIELD.w - FIELD.r); b.x = clamp(b.x + nx * push, FIELD.r, FIELD.w - FIELD.r);
      a.y = clamp(a.y - ny * push, FIELD.r, FIELD.h - FIELD.r); b.y = clamp(b.y + ny * push, FIELD.r, FIELD.h - FIELD.r);
      if (this.t - last < R.ramGap || Math.max(va, vb) < 120) continue;
      this.pair.set(key, this.t);
      const at = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
      const knock = (p, s, n) => { p.kx += s * nx * n; p.ky += s * ny * n; };
      if (!this.canHurt(a) || !this.canHurt(b) || Math.max(va, vb) < R.ramMin) { knock(a, -1, 160); knock(b, 1, 160); this.events.push({ type: 'bump', ...at }); continue; }
      const dmg = (v) => R.ramLow + (R.ramHigh - R.ramLow) * clamp((v - R.ramMin) / (R.speed - R.ramMin), 0, 1);
      this.events.push({ type: 'ram', ...at });
      if (Math.min(va, vb) >= R.ramMin) { knock(a, -1, 620); knock(b, 1, 620); a.stun = b.stun = 0.25; this.hurt(a, dmg(vb) / 2, b, 'ram'); this.hurt(b, dmg(va) / 2, a, 'ram'); continue; }
      const [att, def, s, v] = va > vb ? [a, b, 1, va] : [b, a, -1, vb];
      knock(def, s, 820); knock(att, -s, 260); def.stun = 0.35; def.charge = -1; att.mp = Math.min(R.mp, att.mp + R.ramMp); this.hurt(def, dmg(v), att, 'ram');
    }
  }
  fly(dt) {
    this.bullets = this.bullets.filter((b) => {
      b.a += b.s.turn * dt; b.x += Math.cos(b.a) * b.s.speed * dt; b.y += Math.sin(b.a) * b.s.speed * dt; b.left -= dt;
      if (b.left <= 0 || b.x < 0 || b.y < 0 || b.x > FIELD.w || b.y > FIELD.h) return false;
      for (const p of this.pets) {
        if (p === b.by || !this.canHurt(p) || Math.hypot(p.x - b.x, p.y - b.y) > FIELD.r * 0.8 + b.s.r) continue;
        const h = p.hits.get(b.cast) ?? 0; if (h >= b.s.max) continue;
        p.hits.set(b.cast, h + 1); if (p.hits.size > 40) p.hits.delete(p.hits.keys().next().value);
        p.kx += Math.cos(b.a) * 150; p.ky += Math.sin(b.a) * 150; this.hurt(p, b.s.dmg, b.by, 'shot'); return false;
      }
      return true;
    });
  }
}
/** 照这套参数，两只电脑对打多少秒分出胜负（中位数）；给建房间的人看。 */
function guess(rule, games = 60) {
  const ends = [];
  for (let s = 1; s <= games; s++) { const w = new World(s, rule); w.add({ x: 400 }); w.add({ x: 1200 }); while (w.t < 150 && !w.pets[0].outs && !w.pets[1].outs) { w.step(1 / 60); w.events.length = 0; } ends.push(w.t); }
  return ends.sort((a, b) => a - b)[games >> 1];
}
/** 样机里的电脑对手：假装有人在动鼠标，准头一般。正式程序里没有它。 */
function think(w, p) {
  const r = w.rnd, foes = w.pets.filter((q) => q !== p && p.fight && w.canHurt(q));
  if (!p.plan || w.t > p.plan.until) {
    const foe = foes.length ? foes.sort((a, b) => Math.hypot(a.x - p.x, a.y - p.y) - Math.hypot(b.x - p.x, b.y - p.y))[r() < 0.7 ? 0 : Math.floor(r() * foes.length)] : null;
    if (p.charge >= 0) w.release(p);
    const roll = r(), near = p.hp < w.rule.hp * 0.55 && w.fish[0]; if (near && roll < 0.5) { p.plan = { kind: 'walk', until: w.t + 1.2, x: near.x, y: near.y }; p.cx = near.x; p.cy = near.y; return; }
    if (!foe || roll < 0.4) p.plan = { kind: 'walk', until: w.t + 0.7 + r() * 1.3, x: 120 + r() * 1360, y: 120 + r() * 660 };
    else if (roll < 0.68) p.plan = { kind: 'ram', foe, until: w.t + 0.7 + r() * 0.5, off: (r() - 0.5) * 150 };
    else { const hold = p.mp > w.rule.shots[1].mp + 2 && r() < 0.3 ? 1.05 : 0.1; p.plan = { kind: 'shoot', foe, until: w.t + hold, err: (r() - 0.5) * 0.5 }; w.press(p); }
  }
  const q = p.plan; if (q.kind === 'walk') { p.cx = q.x; p.cy = q.y; return; }
  const dx = q.foe.x - p.x, dy = q.foe.y - p.y, d = Math.hypot(dx, dy) || 1;
  if (q.kind === 'ram') { p.cx = q.foe.x + (dx / d) * 170 - (dy / d) * q.off; p.cy = q.foe.y + (dy / d) * 170 + (dx / d) * q.off; return; }
  const a = Math.atan2(dy, dx) + q.err; p.cx = p.x + Math.cos(a) * 200; p.cy = p.y + Math.sin(a) * 200;
}

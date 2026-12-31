"""才艺素材：所有角色一起画，写进 assets/tricks，并生成 trick_frames.rs。

用法: uv run --with numpy --with pillow --with scipy python tricks.py

青蛙、兔子和测试蛙用 frog.py、rabbit.py、plush.py 的画法重新摆姿势；猫的原图没法用代码画，
就拿现成的帧换头、旋转，再画上同样是霓虹边的道具。

通用才艺（TRICKS）每个角色都有，节奏写在 trick.rs。
专属动作（SPECIALS）是某个角色自己的，在这里登记名字、张数和每张停多久就行，程序不用改：
画法写进对应角色的函数，重跑本脚本，菜单和随机表演会自动带上。
坐标是素材像素：脚底中点为原点，往右为正、往上为负。
"""
import concurrent.futures as cf
import math
import re

import numpy as np
from PIL import Image
from scipy import ndimage

import frog
import plush
import rabbit
from frog import CRATE, curve, ellipse, move

OUT = CRATE / "assets/tricks"
SS, W, H = rabbit.SS, rabbit.W, rabbit.H
SKINS = ("cat", "frog", "rabbit", "plush")
# 名字和张数，顺序与 trick.rs 的 Trick 一致
TRICKS = (("wave", 2), ("dance", 4), ("snack", 2), ("tea", 2), ("read", 2), ("music", 2), ("gum", 3), ("balloon", 2))
# 角色: [(名字, 张数, [(第几张, 停几秒), …])]
SPECIALS = {
    "cat": [],
    "frog": [],
    "rabbit": [],
    "plush": [
        ("check", 4, [(0, 0.9), (1, 1.2), (2, 1.5), (1, 0.8), (3, 1.8)]),
        ("bug", 3, [(0, 1.5), (1, 1.4), (2, 1.9)]),
        ("meeting", 4, [(0, 1.5), (1, 1.4), (0, 1.0), (2, 1.5), (3, 2.0)]),
    ],
}

RED, ORANGE, YELLOW, GREEN = (240, 84, 84), (250, 160, 70), (255, 214, 90), (110, 200, 110)
BLUE, PURPLE, PINK, PAPER = (96, 170, 240), (176, 130, 236), (255, 150, 180), (255, 250, 236)
WHITE = (255, 255, 255)


class CatFig(rabbit.Fig):
    """底图是猫现成的帧。"""

    def __init__(self, name, body=None):
        super().__init__()
        self.base = self.load(name)
        if body:    # 头用 name 的，下巴以下用 body 的
            y = (np.arange(H * SS) / SS - rabbit.FEET[1])[:, None, None]
            t = np.clip((y + 116) / 8, 0, 1).astype(np.float32)
            self.base = self.base * (1 - t) + self.load(body) * t
        self.px = self.base.copy()

    @staticmethod
    def load(name):
        rows = {n: (int(x), int(y)) for n, x, y in re.findall(
            r'assets/frames/(\w+)\.png"\),\s*(-?\d+),\s*(-?\d+)', (CRATE / "src/frames.rs").read_text(encoding="utf-8"))}
        px = np.zeros((H, W, 4), np.float32)
        for n in (name, name + "_eyes"):
            if n in rows:
                a = np.asarray(Image.open(CRATE / f"assets/frames/{n}.png").convert("RGBA"), np.float32) / 255
                a[..., :3] *= a[..., 3:]
                x, y = rows[n][0] + rabbit.FEET[0], rows[n][1] + rabbit.FEET[1]
                box = np.s_[y:y + a.shape[0], x:x + a.shape[1]]
                px[box] = px[box] * (1 - a[..., 3:]) + a
        return np.clip(ndimage.zoom(px, (SS, SS, 1), order=1, grid_mode=True, mode="grid-constant"), 0, 1)

    def _dev(self, pts):
        return [((x + rabbit.FEET[0]) * SS, (y + rabbit.FEET[1]) * SS) for x, y in np.asarray(pts, float)]

    def mask(self, polys=(), strokes=()):
        return super().mask(polys, [(p, np.asarray(r, float) / rabbit.SCALE) for p, r in strokes])

    def again(self, *spots):
        """把底图的这几块重新盖上来，让爪子压在道具前面。"""
        m = ndimage.gaussian_filter(self.mask([ellipse(*s) for s in spots]).astype(np.float32), 1.2 * SS)[..., None]
        self.px = self.px * (1 - m * self.base[..., 3:]) + self.base * m


class Art:
    """同一件道具按三种画风画：猫是暗底霓虹边，青蛙是平涂粗黑边，兔子和测试蛙是柔和的细边。"""

    def __init__(self, skin, fig):
        self.skin, self.f = skin, fig

    def shape(self, rgb, polys=(), strokes=(), alpha=1.0, edge=None):
        f, rgb = self.f, np.array(rgb, float)
        m = f.mask(polys, strokes)
        ys, xs = np.where(m.any(1))[0], np.where(m.any(0))[0]
        pad = 24 * SS
        y0, x0 = max(ys[0] - pad, 0), max(xs[0] - pad, 0)
        box = np.s_[y0:ys[-1] + pad, x0:xs[-1] + pad]
        m = m[box]
        out = ndimage.distance_transform_edt(~m) / SS
        width = {"cat": 2.6, "frog": 5.5}.get(self.skin, 2.2)
        ring = ~m & (out <= width)
        over = lambda c, a: rabbit.Fig._over(f, box, c, np.asarray(a, np.float32))
        if self.skin == "cat":
            line = rgb * 0.75 + 64 if edge is None else np.array(edge)
            over(line, np.exp(-out / 5) * 0.45 * ~m)
            over(rgb * 0.3, m * max(alpha, 0.35))
            over(line, ring)
        elif self.skin == "frog":
            over(frog.INK, ring)
            over(rgb, m)
        else:
            over(np.array(rabbit.BROWN if self.skin == "rabbit" else (52, 48, 44)), ring * 0.95)
            down = np.linspace(-1, 1, m.shape[0])[:, None, None] * 0.09
            over(np.clip(rgb * (1 - down) + 8, 0, 255), m * alpha)

    def line(self, rgb, pts, r=2.4):
        """道具上的细线，不描边。"""
        f, c = self.f, np.array(rgb, float)
        if self.skin == "cat":
            c = c * 0.75 + 64
        m = f.mask(strokes=[(pts, r)])
        rabbit.Fig._over(f, np.s_[:, :], c, m.astype(np.float32))

    # ---- 道具 ----

    def note(self, x, y, rgb, k=1.0, double=False):
        at = lambda pts: move(pts, x, y, 0, k)
        strokes = [(at([(7, 0), (7, -34)]), 2.6 * k)]
        polys = [at(ellipse(0, 0, 9, 7, -20))]
        if double:
            strokes += [(at([(33, -4), (33, -40)]), 2.6 * k), (at([(7, -34), (33, -40)]), 4 * k)]
            polys.append(at(ellipse(26, -4, 9, 7, -20)))
        else:
            strokes.append((at(curve([(7, -34), (16, -26), (17, -15)])), 2.8 * k))
        self.shape(rgb, polys, strokes)

    def swish(self, x, y, angle, side):
        """挥手时手边的两道弧。"""
        for r in (30, 42):
            t = np.radians(np.linspace(angle - 26, angle + 26, 14))
            self.shape(YELLOW, strokes=[(np.stack([x + side * np.cos(t) * r, y + np.sin(t) * r], 1), 1.6)])

    def fish(self, x, y, bitten):
        at = lambda pts: move(pts, x, y, -10, 1.45)
        self.shape(BLUE, [at([(28, 0), (52, -17), (47, 0), (52, 17)])])
        body = ellipse(0, 0, 38, 19)
        if bitten:      # 头这边咬掉一口
            body = np.array([p for p in body if p[0] > -20])
            body = np.vstack([[(-20, 14), (-11, 8), (-17, 1), (-9, -5), (-20, -14)], body[np.argsort(np.arctan2(body[:, 1], body[:, 0]))]])
        self.shape(BLUE, [at(body)])
        for g in (4, 16):
            self.line((190, 225, 255), at(curve([(g, -9), (g + 5, 0), (g, 9)])), 1.5)
        if not bitten:
            self.line((255, 255, 255), at([(-24, -5), (-23.5, -5)]), 3)

    def melon(self, x, y, bitten):
        t = np.linspace(0, math.pi, 40)
        half = lambda r: np.stack([np.cos(t) * r, np.sin(t) * r * 0.82], 1)
        at = lambda pts: move(pts, x, y, 0, 1.15)
        self.shape(GREEN, [at(half(50))])
        flat = lambda rgb, pts: self.f.paint(rgb, [at(pts)])
        flat((236, 250, 214), half(43))
        flat(RED, half(38))
        for sx, sy in ((-20, 9), (0, 18), (20, 9), (0, 5)):
            flat((50, 30, 30), ellipse(sx, sy, 2.6, 4))
        if bitten:      # 上沿缺两口，露出后面的肚皮
            for bx in (-10, 10):
                flat(frog.SKIN, ellipse(bx, -4, 13, 13))
            self.line(frog.INK, at(curve([(-23, -2), (-18, 6), (-10, 9), (-2, 6), (0, 1), (2, 6), (10, 9), (18, 6), (23, -2)])), 2.8)

    def berry(self, x, y, bitten):
        at = lambda pts: move(pts, x, y, 0)
        body = curve([(0, 34), (-24, 14), (-31, -10), (-16, -22), (0, -18), (16, -22), (31, -10), (24, 14), (0, 34)])
        self.shape(RED, [at(body)])
        for sx, sy in ((-15, -5), (0, 0), (15, -5), (-9, 12), (8, 12), (0, 23)):
            self.line(YELLOW, at([(sx, sy), (sx, sy + 2.5)]), 1.7)
        if bitten:
            self.shape((255, 226, 214), [at(curve([(12, -23), (8, -12), (15, -5), (17, 5), (30, 4), (34, -12), (24, -22), (12, -23)]))])
        for a in (-150, -120, -90, -60, -30):
            self.shape(GREEN, [move(ellipse(9, 0, 10, 4), x, y - 20, a)])

    def donut(self, x, y, bitten):
        def cut(ring):      # 右上角咬掉一口：落在缺口里的点改走缺口的弧线
            if not bitten:
                return ring
            b, r = np.array([x + 25, y - 22]), 17
            inside = np.hypot(*(ring - b).T) < r
            i = np.where(np.diff(np.r_[inside[-1], inside].astype(int)) == 1)[0][0]
            ring, inside = np.roll(ring, -i, 0), np.roll(inside, -i)
            m = inside.sum()
            a0, a1 = (math.atan2(*(p - b)[::-1]) for p in (ring[0], ring[m - 1]))
            mid = math.atan2(y - b[1], x - b[0])
            a0, a1 = (mid + math.remainder(a - mid, 2 * math.pi) for a in (a0, a1))
            q = np.linspace(a0, a1, 14)
            return np.vstack([b + np.stack([np.cos(q), np.sin(q)], 1) * r, ring[m:]])

        self.shape((226, 168, 104), [cut(ellipse(x, y, 31, 29))])
        t = np.linspace(0, 2 * math.pi, 60)
        icing = np.stack([x + np.cos(t) * (26 + 2 * np.sin(t * 7)), y - 1 + np.sin(t) * (24 + 2 * np.sin(t * 7))], 1)
        self.f.paint((255, 158, 190), [cut(icing)])
        for i, a in enumerate(range(0, 360, 45)):
            if bitten and a in (270, 315):
                continue
            q = math.radians(a + 12)
            c = np.array([x + math.cos(q) * 18, y + math.sin(q) * 17])
            self.line((YELLOW, BLUE, PAPER, GREEN)[i % 4], [c - (2, 1), c + (2, 1)], 1.7)
        self.shape((112, 70, 40), [ellipse(x, y, 7, 6.5)])

    def cup(self, x, y, steam, phase=0):
        t = np.linspace(-1.35, 1.35, 16)
        rim = [(x + 25 + np.cos(a) * 13, y - 1 + np.sin(a) * 13) for a in t]
        self.shape(PAPER, strokes=[(rim, 3.6)])
        self.shape(PAPER, [[(x - 28, y - 22), (x + 28, y - 22), (x + 24, y + 12), (x + 15, y + 22), (x - 15, y + 22), (x - 24, y + 12)]])
        self.shape((176, 116, 66), [ellipse(x, y - 22, 27, 6)])
        self.line(PINK, curve([(x - 9, y - 4), (x - 5, y - 8), (x, y - 3), (x + 5, y - 8), (x + 9, y - 4), (x, y + 7), (x - 9, y - 4)]), 2.2)
        if steam:
            for i, dx in enumerate((-11, 9)):
                s = 1 if (i + phase) % 2 else -1
                self.shape((236, 240, 246), strokes=[(curve([(x + dx, y - 34), (x + dx + 5 * s, y - 43), (x + dx - 3 * s, y - 52), (x + dx + 3 * s, y - 61)]), 1.8)])

    def book(self, y, turning, k=1.0):
        at = lambda pts: move(pts, 0, y, 0, k)
        for s in (-1, 1):
            self.shape(PURPLE, [at([(0, -36), (s * 78, -46), (s * 80, 34), (0, 44)])])
        for s in (-1, 1):       # 封面朝外，露一圈书页
            self.shape(PAPER, [at([(0, -44), (s * 40, -54), (s * 72, -50), (s * 78, -46), (0, -36)])])
        self.line((236, 226, 255), at([(0, -34), (0, 42)]), 2)
        star = [(math.sin(i * math.pi / 5) * (15 if i % 2 == 0 else 6.5) + 40, -math.cos(i * math.pi / 5) * (15 if i % 2 == 0 else 6.5) - 2) for i in range(10)]
        self.shape(YELLOW, [at(star)])
        for dy in (-10, 2, 14):
            self.line((226, 210, 250), at([(-60, dy - 4), (-22, dy)]), 2)
        if turning:
            self.shape(PAPER, [at(curve([(0, -42), (-10, -66), (-30, -82), (-22, -58), (-14, -44), (0, -36)]))])

    def glasses(self, x, y, gap, r):
        t = np.linspace(0, 2 * math.pi, 40)
        rgb = {"cat": (255, 200, 90), "frog": frog.INK, "rabbit": (120, 78, 60), "plush": (196, 92, 50)}[self.skin]
        pen = {"cat": 2, "frog": 3.4}.get(self.skin, 2.4)
        for s in (-1, 1):
            ring = np.stack([x + s * gap + np.cos(t) * r, y + np.sin(t) * r], 1)
            self.line(rgb, ring, pen)
        self.line(rgb, curve([(x - gap + r, y), (x, y - 4), (x + gap - r, y)]), pen)

    def headphones(self, x, y, rx, ry, k=1.0):
        t = np.linspace(math.pi, 2 * math.pi, 40)
        self.shape(PINK, strokes=[(np.stack([x + np.cos(t) * rx, y + np.sin(t) * ry], 1), 5.5 * k)])
        for s in (-1, 1):
            self.shape(PINK, [ellipse(x + s * rx, y + 6, 17 * k, 28 * k)])
            self.shape((255, 214, 226), [ellipse(x + s * (rx + 3), y + 6, 8 * k, 16 * k)])

    def gum(self, x, y, r):
        self.shape(PINK, [ellipse(x, y, r, r * 0.96)], alpha=0.9)
        self.line((255, 236, 242), curve([(x - r * 0.62, y - r * 0.12), (x - r * 0.5, y - r * 0.45), (x - r * 0.18, y - r * 0.62)]), max(r * 0.07, 2))

    def popped(self, x, y, k):
        """泡泡破了，糊在嘴边，碎片飞出去。"""
        n = 14
        blot = [(x + math.cos(i / n * 2 * math.pi) * k * (30 if i % 2 else 20), y + math.sin(i / n * 2 * math.pi) * k * (21 if i % 2 else 14)) for i in range(n)]
        self.shape(PINK, [curve(blot + blot[:1], 6)])
        self.line((130, 60, 80), ellipse(x, y, 5 * k, 5 * k), 2.5)
        for a in (-8, 32, 68, 112, 148, 188):     # 只往两边和下面飞，不挡眼睛
            q = math.radians(a)
            self.shape(PINK, [ellipse(x + math.cos(q) * 62 * k, y + math.sin(q) * 48 * k, 5 * k, 4 * k)])

    def balloon(self, hand, x, y, k=1.0):
        self.line((230, 230, 240) if self.skin == "cat" else (90, 80, 80), curve([hand, ((hand[0] + x) / 2 + 7, (hand[1] + y + 44 * k) / 2), (x, y + 46 * k)]), 1.7)
        self.shape(RED, [[(x - 6, y + 53 * k), (x + 6, y + 53 * k), (x, y + 42 * k)]])
        self.shape(RED, [curve([(x, y + 45 * k), (x - 28 * k, y + 22 * k), (x - 38 * k, y - 8 * k), (x - 22 * k, y - 38 * k), (x, y - 45 * k), (x + 22 * k, y - 38 * k), (x + 38 * k, y - 8 * k), (x + 28 * k, y + 22 * k), (x, y + 45 * k)])])
        self.line((255, 226, 226), curve([(x - 22 * k, y - 6 * k), (x - 18 * k, y - 22 * k), (x - 8 * k, y - 30 * k)]), 3)

    # ---- 测试蛙上班用的 ----

    def tick(self, x, y, k=1.0):
        self.line(WHITE, [(x - 7 * k, y), (x - 2 * k, y + 6 * k), (x + 8 * k, y - 6 * k)], 2.6 * k)

    def flow(self, x, y, states):
        """流程板：一串步骤，0 没跑到，1 通过，2 失败。"""
        for s in (-1, 1):
            self.shape((150, 112, 76), strokes=[([(x + s * 38, y + 70), (x + s * 54, y + 158)], 3.4)])
        self.shape(PAPER, [rounded(x, y, 64, 82, 10)])
        self.shape((92, 108, 150), [rounded(x, y - 70, 64, 13, 8)])
        self.line(WHITE, [(x - 34, y - 70), (x + 20, y - 70)], 2.6)
        rows = [y - 34, y + 9, y + 52]
        self.line((176, 182, 196), [(x - 38, rows[0]), (x - 38, rows[-1])], 2.2)
        for row, state in zip(rows, states):
            self.shape(((206, 210, 220), (70, 186, 96), RED)[state], [ellipse(x - 38, row, 15, 15)])
            if state == 1:
                self.tick(x - 38, row)
            elif state == 2:
                for s in (-1, 1):
                    self.line(WHITE, [(x - 44, row - 6 * s), (x - 32, row + 6 * s)], 2.6)
            tone = ((206, 210, 220), (150, 208, 164), (240, 160, 160))[state]
            self.line(tone, [(x - 12, row - 6), (x + 46, row - 6)], 3.6)
            self.line(tone, [(x - 12, row + 7), (x + 26, row + 7)], 3)

    def mark(self, x, y, rgb=RED):
        """惊叹号。"""
        self.shape(rgb, [[(x - 7, y - 34), (x + 7, y - 34), (x + 4, y - 4), (x - 4, y - 4)], ellipse(x, y + 9, 6, 6)])

    def sparkle(self, x, y, k=1.0):
        star = [(0, -14), (3.5, -3.5), (14, 0), (3.5, 3.5), (0, 14), (-3.5, 3.5), (-14, 0), (-3.5, -3.5)]
        self.shape(YELLOW, [move(star, x, y, 0, k)])

    def beetle(self, x, y, k=1.0, rot=0):
        at = lambda pts: move(pts, x, y, rot, k)
        for s in (-1, 1):
            for lx in (-12, 0, 12):
                self.line((52, 48, 44), at([(lx, s * 8), (lx + s * 0 + 3, s * 20)]), 1.8 * k)
            self.line((52, 48, 44), at(curve([(20, s * 4), (29, s * 8), (34, s * 14)])), 1.6 * k)
        self.shape((60, 56, 60), [at(ellipse(18, 0, 9, 10))])
        self.shape(RED, [at(ellipse(-1, 0, 19, 15))])
        self.line((52, 48, 44), at([(-19, 0), (16, 0)]), 1.4 * k)
        for sx, sy in ((-8, -7), (5, -8), (-8, 7), (5, 8)):
            self.f.paint((52, 48, 44), [at(ellipse(sx, sy, 3, 3))])

    def lens(self, x, y, r, tail):
        """放大镜。tail 是手柄末端。"""
        d = np.array(tail, float) - (x, y)
        d /= np.hypot(*d)
        self.shape((150, 96, 60), strokes=[([(x + d[0] * (r + 4), y + d[1] * (r + 4)), tail], 5)])
        t = np.linspace(0, 2 * math.pi, 50)
        ring = np.stack([x + np.cos(t) * r, y + np.sin(t) * r], 1)
        self.f.paint((206, 236, 250), [ring], a=0.45)
        self.shape((120, 130, 150), strokes=[(ring, 3.4)])
        self.line(WHITE, curve([(x - r * 0.6, y - r * 0.1), (x - r * 0.45, y - r * 0.45), (x - r * 0.1, y - r * 0.6)]), 2.4)

    def jar(self, x, y):
        self.shape((214, 238, 248), [rounded(x, y, 30, 34, 10)], alpha=0.75)
        self.shape((226, 168, 104), [rounded(x, y - 38, 25, 7, 4)])

    def bubble(self, x, y, side, kind):
        """对话框，尖角朝 side 那边的下方。"""
        self.shape(PAPER, [rounded(x, y, 46, 29, 16), [(x + side * 14, y + 20), (x + side * 34, y + 18), (x + side * 42, y + 46)]])
        if kind == "talk":
            for dy, w in ((-11, 28), (0, 22), (11, 28)):
                self.line((110, 130, 170), [(x - 28, y + dy), (x - 28 + w * 2, y + dy)], 2.6)
        else:
            for dx in (-20, 0, 20):
                self.f.paint((110, 130, 170), [ellipse(x + dx, y, 6, 6)])

    def bulb(self, x, y):
        self.shape(YELLOW, [ellipse(x, y, 19, 20), rounded(x, y + 17, 9, 9, 3)])
        self.shape((160, 166, 180), [rounded(x, y + 30, 9, 6, 3)])
        for a in (-150, -120, -90, -60, -30):
            q = math.radians(a)
            self.shape(YELLOW, strokes=[([(x + math.cos(q) * 30, y + math.sin(q) * 30), (x + math.cos(q) * 39, y + math.sin(q) * 39)], 1.8)])

    def snore(self, x, y):
        for i, k in enumerate((0.8, 1.1, 1.5)):
            zx, zy = x + i * 25, y - i * 27
            self.shape((150, 176, 236), strokes=[([(zx - 7 * k, zy - 8 * k), (zx + 7 * k, zy - 8 * k), (zx - 7 * k, zy + 8 * k), (zx + 7 * k, zy + 8 * k)], 2 * k)])

    def desk(self, y):
        """会议桌和笔记本电脑的背面。"""
        self.shape((168, 118, 78), [rounded(-104, y + 44, 8, 44, 3), rounded(104, y + 44, 8, 44, 3)])
        self.shape((206, 152, 104), [rounded(0, y, 134, 12, 7)])
        self.shape((176, 186, 200), [[(-46, y - 12), (46, y - 12), (40, y - 66), (-40, y - 66)]])
        self.line(WHITE, ellipse(0, y - 39, 6, 6), 2)


def rounded(x, y, w, h, r):
    """圆角方块，w、h 是半宽、半高。"""
    t = np.linspace(0, math.pi / 2, 8)
    corner = np.stack([np.cos(t), np.sin(t)], 1) * r
    out = []
    for i, (sx, sy) in enumerate(((1, 1), (-1, 1), (-1, -1), (1, -1))):
        c = corner if i % 2 == 0 else corner[::-1]
        out.append(c * (sx, sy) + (x + sx * (w - r), y + sy * (h - r)))
    return np.vstack(out)


# ---------------- 每个角色各摆各的 ----------------

def notes(a, n, spread, top):
    side = 1 if n % 2 else -1
    a.note(side * spread, top, (YELLOW, BLUE, PINK, GREEN)[n % 4], 1.1, double=n % 4 >= 2)
    a.note(-side * (spread + 8) - 12, top + 64, (PINK, YELLOW, GREEN, BLUE)[n % 4], 0.85)


def cat(name, n):
    """返回 (图, 整张画转几度)。"""
    if name == "wave":
        f = CatFig(("pat_up_2", "pat_up_3")[n])
        Art("cat", f).swish((86, 97)[n], (-212, -250)[n], -20, 1)
        return f, (0, -2)[n]
    if name == "dance":
        f = CatFig(("pat_up_1", "pat_up_2", "pat_up_3", "pat_up_0")[n])
        notes(Art("cat", f), n, 160, -290)
        return f, (-9, 3, 9, -3)[n]
    if name in ("snack", "tea"):
        f = CatFig(("sit_front", "face_happy", "face_happy", "face_blink")[n + 2 * (name == "tea")], "teary_0")
        a = Art("cat", f)
        if name == "snack":
            a.fish(-6, (-88, -104)[n], n)
        else:
            a.cup(0, (-88, -114)[n], n == 0)
        f.again((-15, -97, 17, 15), (13, -97, 17, 15))
        return f, 0
    if name == "read":
        f = CatFig("sit_front")
        a = Art("cat", f)
        a.glasses(0, -169, 47, 25)
        a.book(-48, n)
        for s in (-1, 1):
            a.shape(ORANGE, [ellipse(s * 72, -34, 13, 11)])
        return f, 0
    if name == "music":
        f = CatFig(("face_happy", "face_blink")[n])
        a = Art("cat", f)
        a.headphones(0, -186, 106, 100)
        notes(a, n, 150, -262)
        return f, (-4, 4)[n]
    if name == "gum":
        f = CatFig(("sit_front", "face_blink", "face_surprised")[n])
        a = Art("cat", f)
        a.gum(0, (-134, -118)[n], (17, 44)[n]) if n < 2 else a.popped(0, -138, 1)
        return f, 0
    f = CatFig("pat_up_3")
    Art("cat", f).balloon((96, -256), (122, 108)[n], -330, 0.9)
    return f, (-4, 4)[n]


def frog_(name, n):
    arm = lambda f, pts, foot=-90, **kw: f.limb(pts, 12, foot, **kw)
    hold = lambda f, y, w: [f.limb([(s * 66, y - 4), (s * 62, y + 20), (s * w, y + 8)], 11, 90 + s * 90, 0.3) for s in (-1, 1)]
    if name == "wave":
        f = frog.sit("happy", "laugh", 4, arms="left", blush=0.5)
        arm(f, [(58, -104), (108, -120), ((112, -172), (142, -156))[n]], (-95, -50)[n], pad=True)
        Art("frog", f).swish((122, 152)[n], (-200, -178)[n], (-30, -10)[n], 1)
        return f, 0
    if name == "dance":
        f = frog.sit(("happy", "open", "happy", "open")[n], ("laugh", "smile")[n % 2], (-7, 0, 7, 0)[n], hy=(0, 8)[n % 2], arms="both", blush=0.5)
        up = {-1: n in (0, 3), 1: n in (2, 3)}
        for s in (-1, 1):
            arm(f, [(s * 58, -104), (s * 108, -118), (s * 118, -172)] if up[s] else [(s * 58, -104), (s * 104, -96), (s * 126, -72)], -90 if up[s] else 90 - s * 40, pad=up[s])
        notes(Art("frog", f), n, 162, -246)
        return f, (-9, 0, 9, 0)[n]
    if name in ("snack", "tea"):
        eyes, mouth = (("wide", "smile"), ("happy", "flat"), ("open", "smile"), ("blink", "flat"))[n + 2 * (name == "tea")]
        f = frog.sit(eyes, mouth, arms="both", blush=0.5)
        a = Art("frog", f)
        if name == "snack":
            y = (-108, -122)[n]
            a.melon(0, y, n)
        else:
            y = (-92, -128)[n]
            a.cup(0, y, n == 0)
        hold(f, y, 52 if name == "snack" else 38)
        return f, 0
    if name == "read":
        f = frog.sit("open", "flat", arms="both", look=(0, 5))
        a = Art("frog", f)
        a.glasses(0, -237, 60, 27)
        a.book(-60, n, 0.95)
        for s in (-1, 1):
            f.limb([(s * 92, -70), (s * 88, -46), (s * 66, -44)], 11, 90 + s * 90, 0.3)
        return f, 0
    if name == "music":
        f = frog.sit(("happy", "blink")[n], "smile", (-4, 4)[n], arms="down", blush=0.4)
        a = Art("frog", f)
        a.headphones(0, -190, 114, 112)
        notes(a, n, 168, -262)
        return f, (-3, 3)[n]
    if name == "gum":
        f = frog.sit(("open", "blink", "white")[n], "flat")
        a = Art("frog", f)
        a.gum(0, (-194, -176)[n], (17, 46)[n]) if n < 2 else a.popped(0, -194, 1)
        return f, 0
    f = frog.sit(("happy", "open")[n], "laugh", arms="left")
    Art("frog", f).balloon((104, -206), (122, 104)[n], -336)
    arm(f, [(58, -104), (100, -134), (104, -178)], pad=True)
    return f, (-4, 4)[n]


def rabbit_(name, n):
    paw = (15, 13)
    hold = lambda f, y, w=30: [f.limb([(s * 44, -86), (s * 46, y + 14), (s * w, y + 4)], paw, 90 + s * 90, 0.9) for s in (-1, 1)]
    if name == "wave":
        f = rabbit.sit("happy", "laugh", 4, arms="left", blush=0.8)
        f.limb([(38, -88), (84, -100), ((96, -146), (118, -130))[n]], (16, 14), (-95, -50)[n], pad=True)
        Art("rabbit", f).swish((98, 122)[n], (-160, -142)[n], (-30, -10)[n], 1)
        return f, 0
    if name == "dance":
        f = rabbit.sit(("happy", "open", "happy", "open")[n], ("laugh", "smile")[n % 2], (-7, 0, 7, 0)[n], hy=(0, 6)[n % 2], arms="both", blush=0.8,
                       ears=(((-26, -20), (0, 20)), ((-18, -10), (18, 10)), ((0, -20), (26, 20)), ((-4, 0), (4, 0)))[n])
        up = {-1: n in (0, 3), 1: n in (2, 3)}
        for s in (-1, 1):
            f.limb([(s * 38, -88), (s * 84, -98), (s * 98, -142)] if up[s] else [(s * 38, -88), (s * 74, -84), (s * 96, -62)], (16, 14), -90 if up[s] else 90 - s * 40, pad=up[s])
        notes(Art("rabbit", f), n, 142, -226)
        return f, (-8, 0, 8, 0)[n]
    if name in ("snack", "tea"):
        eyes, mouth = (("wide", "smile"), ("happy", "chew"), ("open", "smile"), ("blink", "chew"))[n + 2 * (name == "tea")]
        f = rabbit.sit(eyes, mouth, arms="both", blush=0.8, look=(0, 3))
        a = Art("rabbit", f)
        y = ((-78, -92), (-72, -98))[name == "tea"][n]
        a.berry(0, y, n) if name == "snack" else a.cup(0, y, n == 0)
        hold(f, y, 33)
        return f, 0
    if name == "read":
        f = rabbit.sit("open", "flat", arms="both", look=(0, 3))
        a = Art("rabbit", f)
        a.glasses(0, -160, 43, 25)
        a.book(-50, n)
        for s in (-1, 1):
            f.limb([(s * 78, -58), (s * 82, -38), (s * 68, -30)], paw, 90 + s * 90, 0.8, root=0)
        return f, 0
    if name == "music":
        f = rabbit.sit(("happy", "blink")[n], "smile", (-4, 4)[n], blush=0.8, ears=(((-16, -8), (4, 8)), ((-4, -8), (16, 8)))[n])
        a = Art("rabbit", f)
        a.headphones(0, -158, 86, 72, 0.9)
        notes(a, n, 150, -230)
        return f, (-3, 3)[n]
    if name == "gum":
        f = rabbit.sit(("open", "blink", "white")[n], "chew", ears=("up", "up", "perk")[n])
        a = Art("rabbit", f)
        a.gum(0, (-126, -112)[n], (15, 42)[n]) if n < 2 else a.popped(0, -126, 0.95)
        return f, 0
    f = rabbit.sit(("happy", "open")[n], "laugh", arms="left", blush=0.8, ears=((-30, -20), (6, 10)))
    Art("rabbit", f).balloon((106, -178), (136, 118)[n], -318)
    f.limb([(38, -88), (90, -112), (104, -158)], (16, 14), -90, pad=True)
    return f, (-4, 4)[n]


def plush_(name, n):
    """像人一样站着。胳膊用 plush.joint 的角度。"""
    front, flip, down = plush.front, plush.flip, plush.DOWN

    def grip(f, y, w, prop):
        """两手捧着道具：胳膊在道具后面，手在前面。"""
        for s in (-1, 1):
            f.arm([(s * 29, -143), (s * 62, -118), (s * w, y + 6)])
        prop()
        for s in (-1, 1):
            f.blob([ellipse(s * w, y + 6, 17, 17)], shadow=0.2)

    if name == "wave":
        f = front("happy", "laugh", 4, arms=(flip(down), ((108, 164, 2.0), (106, 138, 2.0))[n]), over=True)
        Art("plush", f).swish((106, 132)[n], (-206, -192)[n], (-30, -10)[n], 1)
        return f, 0
    if name == "dance":
        high, low = (108, 164, 2.0), (70, 40, 1.5)
        up = {-1: n in (0, 3), 1: n in (2, 3)}
        f = front(("happy", "open", "happy", "open")[n], ("laugh", "grin")[n % 2], (-8, 0, 8, 0)[n], hy=(0, 6)[n % 2],
                  arms=(flip(high if up[-1] else low), high if up[1] else low), over=True,
                  legs=(((-30, -6), (2, 2)), ((-10, 8), (10, -8)), ((-2, -2), (30, 6)), ((-14, -8), (14, 8)))[n])
        notes(Art("plush", f), n, 166, -292)
        return f, (-7, 0, 7, 0)[n]
    if name in ("snack", "tea"):
        eyes, mouth = (("wide", "grin"), ("happy", "chew"), ("open", "smile"), ("blink", "chew"))[n + 2 * (name == "tea")]
        f = front(eyes, mouth, arms=None, look=(0, 8))
        a = Art("plush", f)
        y = ((-122, -164), (-122, -178))[name == "tea"][n]
        grip(f, y, 36, lambda: a.donut(0, y, n) if name == "snack" else a.cup(0, y, n == 0))
        return f, 0
    if name == "read":      # 站着看书
        f = front("open", "smile", arms=None, look=(0, 9))
        a = Art("plush", f)
        a.glasses(0, -291, 44, 33)
        grip(f, -104, 66, lambda: a.book(-114, n, 0.82))
        return f, 0
    if name == "music":
        f = front(("happy", "blink")[n], "smile", (-5, 5)[n], arms=(((-60, 20), (74, 40)), ((-74, -40), (60, -20)))[n], legs=(((-16, 4), (4, 4)), ((-4, -4), (16, -4)))[n])
        a = Art("plush", f)
        a.headphones(0, -240, 114, 98)
        notes(a, n, 172, -290)
        return f, (-3, 3)[n]
    if name == "gum":
        f = front(("open", "blink", "white")[n], ("smile", "smile", "flat")[n], arms=("down", "hips", ((-80, -140, 1.4), (80, 140, 1.4)))[n])
        a = Art("plush", f)
        a.gum(0, (-216, -194)[n], (17, 46)[n]) if n < 2 else a.popped(0, -220, 1)
        return f, 0
    if name == "check":     # 跑测试流程：一项项过，中途失败，修好后全绿
        eyes, mouth = (("open", "smile"), ("open", "grin"), ("white", "o"), ("happy", "laugh"))[n]
        f = plush.turn(eyes, mouth, (0, 0, -4, -5)[n], hip=(-78, -84), arms=((30, 50), None), look=(7, 4))
        a = Art("plush", f)
        a.flow(146, -168, ((0, 0, 0), (1, 1, 0), (1, 1, 2), (1, 1, 1))[n])
        x = (-90, -142)
        near = [plush.joint(x, 84, 110, 30, 31, 2.2), plush.joint(x, 82, 90, 30, 31, 2.2), plush.joint(x, 100, 172, 30, 31, 1.6), plush.joint(x, -116, -166, 30, 31, 2.1)][n]
        f.arm(near)
        if n == 2:
            a.mark(30, -316)
        if n == 3:
            a.sparkle(222, -272), a.sparkle(56, -300, 0.8), a.sparkle(234, -92, 0.7)
        return f, 0
    if name == "bug":       # 拿放大镜找虫子，发现，装进罐子
        if n < 2:
            f = plush.turn(("smug", "wide")[n], ("flat", "o")[n], (12, 6)[n], lean=(22, 14)[n], hip=(-60, -84), legs=((30, -14), (4, -26)), arms=((40, 60), None), look=(6, 10))
            a = Art("plush", f)
            hand = (104, -92)
            a.lens((150, 176)[n], (-58, -44)[n], (34, 46)[n], hand)
            a.beetle((208, 173)[n], (-20, -44)[n], (0.85, 1.05)[n], (0, -14)[n])     # 找到以后在镜片里放大
            f.arm([(-44, -138), (30, -120), hand])
            if n:
                a.mark(132, -300)
            return f, 0
        f = front("happy", "laugh", -4, arms=None, blush=0.5)
        a = Art("plush", f)
        grip(f, -110, 38, lambda: (a.jar(0, -116), a.beetle(-2, -110, 0.85, -20)))
        a.sparkle(-124, -300), a.sparkle(128, -322, 0.8)
        return f, 0
    if name == "meeting":   # 发言、听别人说、有主意、困了
        eyes, mouth = (("open", "laugh"), ("blink", "smile"), ("wide", "grin"), ("half", "flat"))[n]
        f = front(eyes, mouth, (-3, 4, 0, 10)[n], hx=(0, 0, 0, 8)[n], hy=(0, 3, 0, 14)[n], arms=None, look=((0, 4), (0, 0), (4, -6), (0, 8))[n])
        a = Art("plush", f)
        for s in (-1, 1):
            if s == 1 and n in (0, 2):
                f.arm(plush.joint((29, -143), *((88, 128) if n == 0 else (108, 166)), 30, 31, (1.7, 0, 2.1)[n]))
            else:
                f.arm([(s * 30, -143), (s * 76, -124), (s * 70, -108)])
        a.desk(-88)
        if n == 0:
            a.bubble(-150, -318, 1, "talk")
        elif n == 1:
            a.bubble(158, -322, 1, "dots")
        elif n == 2:
            a.bulb(-120, -330)
        else:
            a.snore(118, -290)
        return f, 0
    f = front(("happy", "open")[n], "laugh", arms=None, legs=(((-20, -34), (8, -10)), ((-8, 10), (20, 34)))[n])
    f.arm(plush.joint((-29, -143), -40, -20, 30, 31))
    Art("plush", f).balloon((118, -232), (150, 134)[n], -330, 0.95)
    f.arm(plush.joint((29, -143), 108, 160, 30, 31, 2.0))
    return f, (-4, 4)[n]


POSES = {"cat": cat, "frog": frog_, "rabbit": rabbit_, "plush": plush_}


def render(job):
    skin, name, n = job
    fig, spin = POSES[skin](name, n)
    a = fig.finish().astype(np.float32) / 255
    fx, fy = frog.FEET if skin == "frog" else rabbit.FEET
    if spin:    # 绕着脚底转，再抬起来一点，免得一只脚陷进地里
        a[..., :3] *= a[..., 3:]
        im = Image.merge("RGBA", [Image.fromarray((a[..., i] * 255 + 0.5).astype(np.uint8)) for i in range(4)])
        lift = round(abs(math.sin(math.radians(spin))) * 60)
        a = np.asarray(im.rotate(-spin, Image.BICUBIC, center=(fx, fy), translate=(0, -lift)), np.float32) / 255
        a = np.dstack([np.clip(a[..., :3] / np.maximum(a[..., 3:], 1e-4), 0, 1), a[..., 3]])
    a = (a * 255 + 0.5).astype(np.uint8)
    a[a[..., 3] < 10] = 0
    keep = a[..., 3] > 0
    # 每个颜色分量留 6 位，和 pack.py 一样
    q = np.minimum((a.astype(int) + 2) // 4 * 4, 255).astype(np.uint8)
    q[a[..., 3] >= 250, 3] = 255
    q[~keep] = 0
    ys, xs = np.where(keep.any(1))[0], np.where(keep.any(0))[0]
    assert ys[0] > 0 and xs[0] > 0 and ys[-1] < H - 1 and xs[-1] < W - 1, f"{job} 画出界了"
    box = (int(xs[0]), int(ys[0]), int(xs[-1]) + 1, int(ys[-1]) + 1)
    path = OUT / f"{skin}_{name}_{n}.png"
    Image.fromarray(q).crop(box).save(path, optimize=True)
    return skin, path.name, box[0] - fx, box[1] - fy, path.stat().st_size


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.png"):
        old.unlink()
    with cf.ProcessPoolExecutor() as pool:
        done = list(pool.map(render, [(s, t, i) for s in SKINS for t, count in TRICKS + tuple(x[:2] for x in SPECIALS[s]) for i in range(count)]))
    text = "//! 由 s2-assets/tools/tricks.py 生成，不要手改。\n"
    for skin in SKINS:
        rows = "\n".join(f'        (include_bytes!("../assets/tricks/{n}"), {x}, {y}),' for s, n, x, y, _ in done if s == skin)
        text += ("\n/// 才艺的每一帧，格式同 `frames::frames`，顺序见 `Trick`。\n#[rustfmt::skip]\n#[inline(never)]\n"
                 f"pub fn {skin}() -> &'static [(&'static [u8], i32, i32)] {{\n    &[\n{rows}\n    ]\n}}\n")
    for skin in SKINS:
        text += f"\n/// 专属动作：依次是第几张、停多少毫秒，张数从通用才艺之后数起。\n#[rustfmt::skip]\npub const {skin.upper()}_SPECIALS: &[&[(u8, u32)]] = &["
        first = 0
        for name, count, shots in SPECIALS[skin]:
            text += f"\n    // {name}\n    &[" + ", ".join(f"({first + i}, {round(secs * 1000)})" for i, secs in shots) + "],"
            first += count
        text += "\n];\n" if first else "];\n"
    (CRATE / "src/trick_frames.rs").write_bytes(text.encode())
    print(len(done), "帧，共", sum(d[4] for d in done) // 1024, "KB")


if __name__ == "__main__":
    main()

"""兔子素材：全部用代码画，不需要参考图。直接写进 moni-core，并生成 rabbit_frames.rs。

用法: uv run --with numpy --with pillow --with scipy python rabbit.py

绘本风：奶油色短绒毛、细棕边、粉色长耳朵、腮红、小眉毛和 Y 形嘴。
帧名、顺序和猫（pack.py 的 ORDER）完全一样，所以动作规则两边共用。
坐标是素材像素（再统一乘 SCALE）：脚底中点为原点，往右为正、往上为负，侧面一律朝右画。
"""
import concurrent.futures as cf
import math
import re
import zlib

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

from frog import CRATE, curve, ellipse, move

OUT = CRATE / "assets/rabbit"
SS = 2                      # 先画两倍大再缩小，边缘才平滑
W, H = 640, 540
FEET = (320, 440)
SCALE = 0.9                 # 连耳朵一共 300 高
EDGE = 2.6                  # 外轮廓的粗细

CREAM, LIGHT, SHADE = (251, 240, 222), (255, 252, 244), (226, 196, 164)
BROWN, LINE = (134, 102, 84), (104, 68, 60)
EYE, EYE_RIM = (42, 46, 58), (92, 66, 58)
WHITE, TEAR = (255, 255, 255), (150, 215, 250)
PINK, DEEP_PINK, BLUSH, MOUTH = (244, 176, 170), (222, 134, 134), (246, 150, 138), (150, 62, 66)

# 两只耳朵各自的（倾角，弯曲）：0 朝上，正数往右倒
EARS = {
    "up": ((-9, -5), (9, 5)),
    "perk": ((-3, 2), (3, -2)),
    "tip": ((-10, -5), (22, 105)),
    "low": ((-50, -35), (50, 35)),
    "droop": ((-72, -85), (72, 85)),
    "back": ((-58, -22), (-42, -26)),
    "wind": ((-74, -10), (-60, -14)),
}


class Fig:
    """一张画，先画的在后面。每一块都有自己的绒毛边和明暗，压在别的块上会落一点影子。"""

    # 毛色、亮毛、暗处、描边、落在身上的影子；换角色时改这几个
    base, light, shade, rim, cast = CREAM, LIGHT, SHADE, BROWN, (188, 146, 116)
    dense, depth = 150, 9   # 毛有多密（越小越密），边上暗下去的范围
    pile, glint = 1.0, (0.75, 0.45)     # 毛的长短，亮毛和暗毛有多明显

    def __init__(self, turn=None, fluff=1.0):
        self.px = np.zeros((H * SS, W * SS, 4), np.float32)     # 预乘
        self.turn = turn    # (圆心x, 圆心y, 角度)：整张画绕着转，只给滚成的球用
        self.fluff = fluff
        self.last = None    # 最近一块的范围，脸上的颜色不画出去

    # ---- 基本画法 ----

    def _dev(self, pts):
        pts = np.asarray(pts, float)
        if self.turn:
            cx, cy, a = self.turn
            pts = move(pts - (cx, cy), cx, cy, a)
        return [((x * SCALE + FEET[0]) * SS, (y * SCALE + FEET[1]) * SS) for x, y in pts]

    def mask(self, polys=(), strokes=()):
        """polys 是多边形；strokes 是 (点, 半径)，半径可以每个点不同。"""
        im = Image.new("L", (W * SS, H * SS), 0)
        d = ImageDraw.Draw(im)
        for p in polys:
            d.polygon(self._dev(p), fill=255)
        for pts, r in strokes:
            dev = np.array(self._dev(pts))
            rs = np.broadcast_to(np.asarray(r, float), (len(dev),)) * SS * SCALE
            for (x, y), q in zip(dev, rs):
                d.ellipse((x - q, y - q, x + q, y + q), fill=255)
            for a, b, ra, rb in zip(dev, dev[1:], rs, rs[1:]):
                v = b - a
                n = np.array([-v[1], v[0]]) / max(np.hypot(*v), 1e-6)
                d.polygon([tuple(a + n * ra), tuple(b + n * rb), tuple(b - n * rb), tuple(a - n * ra)], fill=255)
        return np.asarray(im) > 127

    def _over(self, box, rgb, a):
        """rgb 可以是一个颜色，也可以每个像素不同。"""
        a = a[..., None].astype(np.float32)
        rgb = np.broadcast_to(np.asarray(rgb, np.float32) / 255, a.shape[:2] + (3,))
        self.px[box] = self.px[box] * (1 - a) + np.dstack([rgb, np.ones(a.shape[:2], np.float32)]) * a

    def blob(self, polys=(), strokes=(), fur=1.0, smooth=3.0, base=None, fade=None, shadow=0.3):
        """一块毛茸茸的身体。fade 是 (x, y, 半径)：这附近不描边，和下面那块连成一片。"""
        base = self.base if base is None else base
        m = self.mask(polys, strokes)
        ys, xs = np.where(m.any(1))[0], np.where(m.any(0))[0]
        pad = 36 * SS
        y0, x0 = max(ys[0] - pad, 0), max(xs[0] - pad, 0)
        box = np.s_[y0:ys[-1] + pad, x0:xs[-1] + pad]
        soft = ndimage.gaussian_filter(m[box].astype(np.float32), smooth * SS)
        m = soft > 0.5
        cy, cx = (np.array(ndimage.center_of_mass(m)))
        rng = np.random.default_rng(zlib.crc32(np.int64([m.sum(), len(ys), len(xs)]).tobytes()))
        m = self._tufts(m, soft, rng, fur * self.fluff)
        if not self.turn:       # 脚不陷进地里
            m[max(int((FEET[1] + 1) * SS) - y0, 0):] = False
        d = ndimage.distance_transform_edt(m) / SS
        yy, xx = np.mgrid[:m.shape[0], :m.shape[1]].astype(np.float32)
        rows = np.where(m.any(1))[0]
        down = np.clip((yy - rows[0]) / max(rows[-1] - rows[0], 1), 0, 1)
        dark = np.clip(0.55 * np.exp(-d / self.depth) + 0.34 * down**2, 0, 1)[..., None]
        rgb = np.array(base) * (1 - dark) + np.array(self.shade) * dark
        for tone, a in zip((self.light, self.shade), self.glint):
            hair = (self._hair(m, d, (cx, cy), rng, fur) * a)[..., None]
            rgb = rgb * (1 - hair) + np.array(tone) * hair
        edge = np.clip(EDGE - d + 0.5, 0, 1)[..., None] * 0.92
        rgb = rgb * (1 - edge) + np.array(self.rim) * edge
        a = m.astype(np.float32)
        keep = np.ones_like(a)
        if fade:
            (fx, fy), = self._dev([fade[:2]])
            r = np.hypot(xx + x0 - fx, yy + y0 - fy) / (fade[2] * SS * SCALE)
            ramp = np.clip((r - 0.55) / 0.45, 0, 1)
            keep = np.where(self.px[box][..., 3] > 0.98, ramp * ramp * (3 - 2 * ramp), 1)
        # 落在下面那块身上的影子
        cast = ndimage.gaussian_filter(np.roll(a, 5 * SS, 0), 5 * SS) * shadow * keep
        under = self.px[box][..., 3:]
        self.px[box][..., :3] = self.px[box][..., :3] * (1 - cast[..., None]) + np.array(self.cast) / 255 * under * cast[..., None]
        self._over(box, rgb, a * keep)
        self.last = np.zeros(self.px.shape[:2], bool)
        self.last[box] = m & (d > EDGE)

    def _tufts(self, m, soft, rng, fur):
        """沿着轮廓长出一撮撮短毛，毛尖往下倒。"""
        rim = m & ~ndimage.binary_erosion(m)
        ys, xs = np.where(rim)
        cell = 9 * SS
        _, first = np.unique((ys // cell) * 10000 + xs // cell, return_index=True)
        gy, gx = np.gradient(soft)
        im = Image.fromarray(m.astype(np.uint8) * 255)
        draw = ImageDraw.Draw(im)
        for i in first:
            y, x = ys[i], xs[i]
            n = -np.array([gx[y, x], gy[y, x]])
            size = np.hypot(*n)
            if size < 1e-6:
                continue
            n /= size
            t = np.array([-n[1], n[0]])
            if t[1] < 0:
                t = -t
            tip = (n * rng.uniform(0.4, 0.75) + t * 0.85) * rng.uniform(4, 9.5) * fur * SS
            w = rng.uniform(2.6, 4.2) * SS
            p = np.array([x, y], float)
            draw.polygon([tuple(p - n * 3 * SS - t * w), tuple(p + n * 0.5 * SS - t * w), tuple(p + tip), tuple(p - n * 3 * SS + t * w)], fill=255)
        return np.asarray(im) > 127

    def _hair(self, m, d, center, rng, fur):
        """身上一根根淡淡的毛，从中间往外、往下长。"""
        im = Image.new("L", m.shape[::-1], 0)
        draw = ImageDraw.Draw(im)
        ys, xs = np.where(d > 7)
        if len(ys):
            for i in rng.integers(0, len(ys), int(len(ys) / (self.dense * SS * SS)) + 1):
                p = np.array([xs[i], ys[i]], float)
                v = p - center
                v = v / (np.hypot(*v) + 30 * SS) + (0, 0.55)
                v = v / np.hypot(*v) * rng.uniform(6, 12) * SS * min(fur, 1.2) * self.pile
                bend = np.array([-v[1], v[0]]) * rng.uniform(-0.18, 0.18)
                draw.line([tuple(p), tuple(p + v * 0.5 + bend), tuple(p + v)], fill=int(rng.uniform(120, 255)), width=SS)
        a = ndimage.gaussian_filter(np.asarray(im, np.float32) / 255, 0.5 * SS)
        return np.clip(a * 1.5, 0, 1) * (d > 4)

    def paint(self, rgb, polys=(), strokes=(), clip=None, a=1.0, blur=0.0):
        """涂一块颜色。blur 让边缘化开。"""
        m = self.mask(polys, strokes)
        ys, xs = np.where(m.any(1))[0], np.where(m.any(0))[0]
        if not len(ys):
            return
        pad = int(blur * 4) + 1
        box = np.s_[max(ys[0] - pad, 0):ys[-1] + pad, max(xs[0] - pad, 0):xs[-1] + pad]
        m = m[box].astype(np.float32)
        if blur:
            m = ndimage.gaussian_filter(m, blur)
        if clip is not None:
            m = m * clip[box]
        self._over(box, rgb, m * a)

    def pen(self, pts, r=3.0, rgb=LINE, clip=None):
        self.paint(rgb, strokes=[(pts, r)], clip=clip)

    def glow(self, pts, rgb, a, blur):
        """边缘化开的颜色：腮红、鼻头、眉毛。"""
        self.paint(rgb, [pts], clip=self.last, a=a, blur=blur * SS * SCALE)

    # ---- 四肢和尾巴 ----

    def limb(self, pts, r=(17, 14), foot=None, size=1.0, pad=False, root=1.5):
        """一条胳膊或腿。foot 是脚往哪边伸（0 右，90 下）；pad 露出粉色肉垫；root 是根部化开的范围。"""
        pts = curve(pts)
        end = pts[-1]
        q = math.radians(foot if foot is not None else 90)
        paw = ellipse(end[0] + math.cos(q) * 6 * size, end[1] + math.sin(q) * 6 * size, r[1] * 1.12 * size + 5, r[1] * 1.08 * size, math.degrees(q))
        self.blob([paw], [(pts, np.linspace(r[0], r[1], len(pts)))], fur=0.32, fade=(*pts[0], r[0] * root) if root else None, shadow=0.2)
        c = end + np.array([math.cos(q), math.sin(q)]) * 7 * size
        if pad:
            self.pads(c, foot, r[1] * size / 14)

    def pads(self, c, angle, k=1.0):
        at = lambda *e: move(ellipse(*e), c[0], c[1], angle, k)
        self.paint(PINK, [at(-3, 0, 5.5, 7)] + [at(7, dy, 3, 2.8) for dy in (-7, 0, 7)], clip=self.last)

    def foot(self, x, y, rot=0.0, k=1.0, sole=False):
        """大脚板。sole 是脚底朝外。"""
        self.blob([ellipse(x, y, 34 * k, 15 * k, rot)], fur=0.3, shadow=0.2)
        if sole:
            self.paint(PINK, [move(ellipse(-6, 0, 11, 6), x, y, rot, k)] + [move(ellipse(16, dy, 4, 3), x, y, rot, k) for dy in (-6, 1, 7)], clip=self.last)

    def tail(self, x, y, r=21):
        self.blob([ellipse(x, y, r, r * 0.92)], fur=1.0, base=LIGHT)

    # ---- 头 ----

    def ear(self, base, tilt, k, angle, bend, back=False, narrow=1.0):
        n = 26
        t = np.linspace(0, 1, n)
        # 弯折集中在中段，看起来像耳朵折下来
        a = np.radians(angle + tilt + bend / (1 + np.exp(-(t - 0.45) * 12)))
        step = 128 * k / (n - 1)
        x = base[0] + np.concatenate([[0], np.cumsum(np.sin(a[1:]) * step)])
        y = base[1] - np.concatenate([[0], np.cumsum(np.cos(a[1:]) * step)])
        pts = np.stack([x, y], 1)
        r = np.interp(t, [0, 0.25, 0.55, 0.8, 0.94, 1], [14, 19, 22, 17.5, 10, 6]) * k * narrow
        self.blob(strokes=[(pts, r)], fur=0.45, smooth=2)
        if back:
            return
        s = slice(2, -3)
        clip = self.last
        self.paint(DEEP_PINK, strokes=[(pts[s], r[s] * 0.60)], clip=clip, a=0.55)
        self.paint(PINK, strokes=[(pts[s], r[s] * 0.54)], clip=clip, blur=1.6 * SS)
        self.paint(DEEP_PINK, strokes=[(pts[4:-8], r[4:-8] * 0.18)], clip=clip, a=0.6, blur=3 * SS)

    def head(self, x, y, view="front", tilt=0.0, eyes="open", mouth="flat", blush=0.55, look=(0, 0), k=1.0, layer=None, ears="up"):
        """layer="face" 时不画眼珠，眼珠另存一层，由程序平移来看光标。"""
        at = lambda pts: move(pts, x, y, tilt, k)
        E = lambda *a: at(ellipse(*a))
        back = "back" in view
        if view in ("q", "backq"):
            skull = [E(0, -6, 77, 61), E(-28, 20, 55, 45), E(36, 21, 53, 42)]
            roots, face, spots = [(-28, -50), (28, -52)], 20, [(-20, 1.0), (58, 0.86)]
            cheeks = [-44, 72]
        elif view == "side":
            skull = [E(-6, -6, 75, 61), E(-26, 18, 54, 46), E(40, 20, 48, 37)]
            roots, face, spots = [(-14, -52), (6, -53)], 66, [(42, 0.92)]
            cheeks = [32]
        else:
            skull = [E(0, -6, 78, 61), E(-32, 20, 55, 45), E(32, 20, 55, 45)]
            roots, face, spots = [(-34, -48), (34, -48)], 0, [(-43, 1.0), (43, 1.0)]
            cheeks = [-58, 58]
        pair = EARS[ears] if isinstance(ears, str) else ears
        order = (1, 0) if view in ("q", "side", "backq") else (0, 1)
        for i in order:
            self.ear(at([roots[i]])[0], tilt, k, *pair[i], back=back, narrow=0.86 if view != "front" and i == 1 else 1.0)
        self.blob(skull, smooth=5, shadow=0.45)
        if back:
            return
        for cx in cheeks:
            self.glow(at(ellipse(cx, 23, 17, 12)), BLUSH, blush, 7)
        kinds = (eyes, eyes) if isinstance(eyes, str) else eyes
        for i, ((ex, narrow), kind) in enumerate(zip(spots, kinds)):
            side = -1 if i == 0 and len(spots) == 2 else 1
            if kind not in ("grumpy", "sad", "white"):
                self.glow(at(ellipse(ex - side * 3, -31, 8, 3.6, side * 14)), (206, 164, 128), 0.8, 2)
            self._eye(at, ex, -2, kind, side, look, layer, narrow)
        self._mouth(at, mouth, face)

    def _eye(self, at, ex, ey, kind, side, look, layer, narrow):
        E = lambda dx, dy, rx, ry: at(ellipse(ex + dx, ey + dy, rx, ry))
        L = lambda pts: at(np.array(pts, float) + (ex, ey))
        arc = lambda up, w: L([(w * t, up * (1 - t * t) - up / 2) for t in np.linspace(-1, 1, 17)])
        if kind in ("blink", "sleep"):
            return self.pen(arc(9, 14 * narrow), 3.2)
        if kind == "happy":
            return self.pen(arc(-14, 14 * narrow), 3.4)
        if kind == "squint":
            return self.pen(L([(side * 12, -9), (-side * 10, 0), (side * 12, 9)]), 3.4)
        if kind == "dizzy":
            t = np.linspace(0, 4.4 * math.pi, 80)
            r = 1 + t * 1.25
            return self.pen(L(np.stack([np.cos(t) * r, np.sin(t) * r], 1)), 2.4)
        if kind == "white":
            self.paint(EYE_RIM, [E(0, 0, 23, 25)])
            self.paint(WHITE, [E(0, 0, 20, 22)])
            return self.paint(EYE, [E(0, 1, 6, 7)])
        if kind in ("spark", "teary"):
            self.paint(EYE_RIM, [E(0, 0, 21, 24)])
            self.paint(EYE, [E(0, 0, 19, 22)])
            if kind == "spark":
                star = [(0, -12), (3.4, -3.4), (12, 0), (3.4, 3.4), (0, 12), (-3.4, 3.4), (-12, 0), (-3.4, -3.4)]
                self.paint(WHITE, [L(np.array(star) + (-3, -5)), E(8, 11, 4, 4)])
            else:
                self.paint(WHITE, [E(-6, -8, 7, 7), E(8, 4, 4, 4)])
                self.paint(TEAR, [E(0, 16, 13, 6)])
            return
        lid = {"half": (-3, 0), "grumpy": (-6, -7), "sad": (-11, 6), "smug": (-4, 2)}.get(kind)
        clip = None
        if lid:
            h, slope = lid
            clip = self.mask([L([(-40, h + slope * -side * 2), (40, h + slope * side * 2), (40, 50), (-40, 50)])])
        if layer != "face":
            k = 1.18 if kind == "wide" else 1.0
            self.pupil(E, *look, 13 * k * narrow, 17 * k, clip)
        if lid:
            h, slope = lid
            self.pen(L([(-17, h - slope * side), (17, h + slope * side)]), 3)

    def pupil(self, E, lx, ly, rx, ry, clip=None):
        self.paint(EYE_RIM, [E(lx, ly, rx + 1.8, ry + 1.8)], clip=clip)
        self.paint(EYE, [E(lx, ly, rx, ry)], clip=clip)
        self.paint((86, 94, 112), [E(lx, ly + ry * 0.55, rx * 0.6, ry * 0.3)], clip=clip, a=0.6)
        self.paint(WHITE, [E(lx + rx * 0.25, ly - ry * 0.42, 4.6, 5), E(lx - rx * 0.4, ly - ry * 0.05, 2, 2.2)], clip=clip)

    def _mouth(self, at, kind, c):
        head = self.last
        line = lambda pts, r=2.7: self.pen(at(curve([(c + x, y) for x, y in pts])), r, clip=head)
        self.glow(at(ellipse(c, 9, 13, 9)), BLUSH, 0.75, 4)
        self.paint(DEEP_PINK, [at([(c - 8, 9), (c, 7), (c + 8, 9), (c + 2, 15), (c - 2, 15)])], clip=head)
        line([(-9, 8), (-5, 13), (0, 16), (5, 13), (9, 8)])
        if kind in ("open", "laugh", "pant", "o"):
            h, w = {"open": (32, 21), "laugh": (22, 20), "pant": (22, 20), "o": (15, 10)}[kind]
            if kind == "o":
                shape = lambda g: at(ellipse(c, 37, w + g, h * 0.75 + g))
            else:
                shape = lambda g: at([(c + (w + g) * math.cos(t), 29 - g + (h + 2 * g) * math.sin(t)) for t in np.linspace(0, math.pi, 30)])
            line([(0, 16), (0, 29)])
            self.paint(LINE, [shape(3.5)])
            self.paint(MOUTH, [shape(0)])
            inside = self.mask([shape(0)])
            self.paint(PINK, [at(ellipse(c, 29 + h * 0.95, w * 0.62, h * 0.42))], clip=inside)
            if kind != "o":     # 两颗大门牙
                self.paint(WHITE, [at([(c - 7, 27), (c + 7, 27), (c + 6, 37), (c - 6, 37)])], clip=inside)
                self.pen(at([(c, 28), (c, 36)]), 0.8, clip=inside)
            if kind == "pant":
                self.tongue(at, [(c + 2, 42), (c + 4, 54), (c + 3, 62)], 9)
            return
        shapes = {
            "smile": [(-19, 26), (-13, 33), (-6, 33), (0, 26), (6, 33), (13, 33), (19, 26)],
            "chew": [(-9, 30), (-4, 33), (0, 30), (4, 33), (9, 30)],
            "flat": [(-8, 37), (-4, 32.5), (0, 31), (4, 32.5), (8, 37)],
            "frown": [(-15, 41), (-8, 32), (0, 28), (8, 32), (15, 41)],
            "wavy": [(-18, 34), (-11, 29), (-4, 35), (4, 29), (11, 35), (18, 30)],
        }
        line([(0, 16), (0, 31 if kind == "flat" else 28)])
        line(shapes["smile" if kind == "blep" else kind])
        if kind == "blep":
            self.tongue(at, [(c + 7, 34), (c + 8, 41)], 7)

    def tongue(self, at, pts, r):
        p = at(curve(pts))
        self.pen(p, r)
        self.pen(p, r - 3, (244, 140, 146))

    # ---- 小道具 ----

    def drop(self, x, y, k=1.0):
        """汗滴、眼泪。"""
        pts = np.array([(0, -15), (7, -1), (8, 6), (5, 11), (0, 13), (-5, 11), (-8, 6), (-7, -1)])
        self.paint((70, 130, 170), [move(pts * 1.28, x, y, 0, k)])
        self.paint(TEAR, [move(pts, x, y, 0, k)])

    def carrot(self, x, y, rot, bite):
        at = lambda pts: move(pts, x, y, rot)
        for a in (-24, 0, 24):
            leaf = move(ellipse(16, 0, 18, 6), 28, 0, a)
            self.paint((70, 110, 50), [at(move(ellipse(16, 0, 20.5, 8.5), 28, 0, a))])
            self.paint((122, 180, 84), [at(leaf)])
        cut = -30 + bite * 14
        body = [(cut, -9 - bite * 2), (0, -14), (24, -14), (33, 0), (24, 14), (0, 14), (cut, 9 + bite * 2)]
        self.paint((150, 76, 34), [at(np.array(body) * 1.0)], [(at(body + body[:1]), 3)])
        self.paint((246, 146, 62), [at(body)])
        for px in (4, 16):
            self.pen(at([(px, -11), (px + 1, -3)]), 1.6, (206, 104, 40))

    def finish(self):
        """缩回一倍大。返回未预乘的 RGBA。"""
        out = self.px.reshape(H, SS, W, SS, 4).mean((1, 3))
        al = out[..., 3:]
        rgb = np.where(al > 1e-4, out[..., :3] / np.maximum(al, 1e-4), 0)
        return (np.dstack([rgb, al]).clip(0, 1) * 255 + 0.5).astype(np.uint8)


# ---------------- 姿势 ----------------

def sit(eyes="open", mouth="flat", tilt=0.0, hx=0, hy=0, arms="down", layer=None, view="front", **kw):
    """正脸坐着，两只大脚板露在前面。

    arms: down 两手垂在身前，left/right 只留这一边（另一只由调用的人画），face 捂脸，peek 露一只眼，chest 抱胸前。
    """
    f = Fig()
    back = view == "back"
    if back:
        for s in (-1, 1):
            f.foot(s * 50, -13, s * 6)
    f.blob([ellipse(0, -66, 58, 62), ellipse(-32, -38, 40, 37), ellipse(32, -38, 40, 37)], smooth=5)
    if back:
        f.tail(0, -30, 24)
    else:
        f.glow(ellipse(0, -70, 30, 34), LIGHT, 0.9, 12)
        for s in (-1, 1):
            f.foot(s * 45, -15, s * 10)
        for s in {"down": (-1, 1), "left": (-1,), "right": (1,)}.get(arms, ()):
            f.limb([(s * 26, -92), (s * 24, -60), (s * 17, -22)], (16, 13), 90, 0.95)
    if arms == "chest":
        for s in (-1, 1):
            f.limb([(s * 44, -84), (s * 38, -62), (s * 15, -66)], (15, 13), 90 + s * 90, 0.9)
    f.head(hx, -158 + hy, view, tilt, eyes, mouth, layer=layer, **kw)
    if arms in ("face", "peek"):
        for s in (-1, 1):
            low_arm = arms == "peek" and s < 0
            f.limb([(s * 52, -84), (s * 66, -108), (s * 44, -104 if low_arm else -152)], (15, 14), -90 - s * 12)
    return f


def side(eyes="open", mouth="flat", tilt=0.0, view="q", head=(20, -158), arm=None, layer=None, hind=True, **kw):
    """朝右坐着，尾巴在后面。arm 是伸出去那条胳膊的走向；不给就撑在地上。"""
    f = Fig()
    f.tail(-78, -36)
    f.limb([(38, -84), (44, -50), (46, -15)], (16, 12), 0, root=0)
    f.blob([ellipse(-18, -60, 60, 58, -10), ellipse(14, -76, 44, 48)], smooth=5)
    if view != "backq":
        f.glow(ellipse(34, -76, 18, 30), LIGHT, 0.9, 9)
    if hind:
        f.blob([ellipse(-32, -42, 42, 38, -8)], fade=(-22, -74, 52), shadow=0.2)
        f.foot(-8, -14, 0, 1.06)
    if arm is None:
        f.limb([(20, -84), (22, -50), (24, -15)], (17, 13), 0)
    f.head(*head, view, tilt, eyes, mouth, layer=layer, **kw)
    if arm is not None:
        f.limb(arm[0], (17, 14), *arm[1:])
    return f


def low(eyes="open", mouth="flat", tilt=0.0, head=(46, -100), body=(-24, -50, 82, 48, -6), view="q", layer=None, arm=True, foot=True, **kw):
    """朝右趴着，揣着手。"""
    f = Fig()
    bx, by, rx, ry, rot = body
    f.tail(bx - rx * 0.98, by + 4)
    if arm:
        f.limb([(54, -50), (68, -28), (74, -13)], (15, 12), 0, 0.9, root=0)
    f.blob([ellipse(*body), ellipse(20, -52, 46, 42)], smooth=5)
    f.blob([ellipse(bx - 32, -42, 42, 38, -10)], fade=(bx - 18, -72, 54), shadow=0.2)
    if foot:
        f.foot(bx - 10, -14)
    if arm:
        f.limb([(28, -48), (42, -28), (50, -14)], (16, 13), 0, 0.9)
    f.head(*head, view, tilt, eyes, mouth, layer=layer, **kw)
    return f


def flat(eyes, mouth, tilt=0.0, **kw):
    """趴成一张饼，四肢摊开。"""
    f = Fig()
    f.limb([(-80, -30), (-120, -26), (-150, -15)], (18, 14), 180, root=0)
    f.tail(-124, -50, 19)
    f.blob([ellipse(-40, -36, 92, 35, -3)])
    f.limb([(-86, -28), (-108, -16), (-134, -14)], (19, 14), 180)
    f.limb([(104, -36), (130, -22), (146, -13)], (14, 12), 0, root=0)
    f.head(64, -70, "q", tilt, eyes, mouth, k=0.94, **{"ears": "droop", **kw})
    f.limb([(18, -34), (30, -20), (44, -13)], (16, 13), 0)
    return f


def leap(body, head, hind, fore, tilt=0.0, eyes="open", mouth="smile", view="q", foot=(170, 40), far=(16, -6), pad=False, ears="back", **kw):
    """朝右蹦的一瞬间。hind、fore 是近处后腿、前腿的走向。"""
    f = Fig()
    shift = lambda pts, d: [(x + d[0], y + d[1]) for x, y in pts]
    bx, by, rx, ry, rot = body
    q = math.radians(rot)
    f.limb(shift(hind, far), (19, 13), foot[0], 1.15, root=0)
    f.limb(shift(fore, (far[0] + 8, far[1])), (15, 12), foot[1], root=0)
    f.tail(bx - math.cos(q) * rx * 0.97, by - math.sin(q) * rx * 0.97 - 8)
    f.blob([ellipse(*body)], smooth=5)
    f.blob([ellipse(hind[0][0] + 6, hind[0][1], 40, 34, rot)], fade=(hind[0][0] + 22, hind[0][1] - 20, 52), shadow=0.15)
    f.limb(hind, (22, 14), foot[0], 1.2, pad=pad, root=1.9)
    f.limb(fore, (17, 13), foot[1])
    f.head(*head, view, tilt, eyes, mouth, ears=ears, **kw)
    return f


def hop_front(phase, back):
    """迎面（或背对）蹦过来的 8 帧，前 4 帧和后 4 帧左右脚错开一点。"""
    lift = (4, 0, 24, 34)[phase % 4]
    squash = (2, 12, -6, -4)[phase % 4]
    lean = (-5, 5)[phase // 4] * (0.4 if phase % 4 in (0, 1) else 1)
    air = phase % 4 in (2, 3)
    f = Fig()
    if air and not back:
        for s in (-1, 1):
            f.limb([(s * 34, -46 - lift), (s * 48, -30 - lift), (s * 44 + lean, -14 - lift * 0.5)], (20, 15), 90, 1.1, root=0)
    f.blob([ellipse(0, -66 - lift + squash * 0.6, 58 + squash * 0.6, 58 - squash * 0.6), ellipse(-28, -46 - lift, 38, 34), ellipse(28, -46 - lift, 38, 34)], smooth=5)
    if back:
        f.tail(0, -40 - lift, 24)
    else:
        f.glow(ellipse(0, -76 - lift, 28, 28), LIGHT, 0.9, 12)
    for s in (-1, 1):
        if air and back:
            f.foot(s * 34 + lean, -16 - lift * 0.5, 90, 0.8, sole=True)
        elif not air:
            f.foot(s * 46, -14, s * 10)
        if not back:
            y = -92 - lift + squash
            if air:
                f.limb([(s * 28, y), (s * 34, y + 22), (s * 26, y + 38)], (15, 13), 90)
            else:
                f.limb([(s * 24, y), (s * 22, -50), (s * 17, -17)], (15, 13), 90)
    flop = (0, 16, -4, -2)[phase % 4]
    f.head(lean * 0.6, -160 - lift + squash, "back" if back else "front", lean * 0.5, "open", "laugh" if air else "flat",
           ears=((-10 - flop, -5 - flop), (10 + flop, 5 + flop)))
    return f


def held(swing, eyes, curl=False):
    f = Fig()
    x = swing * 0.6
    if not curl:
        for s in (-1, 1):
            f.limb([(s * 24, -74), (s * 30 + x * 0.6, -44), (s * 24 + x * 1.2, -16)], (20, 14), 90 - x * 0.7, 1.15, root=0)
    f.blob([ellipse(swing * 0.2, -100, 50, 58, -swing * 0.2)], smooth=5)
    f.glow(ellipse(swing * 0.2, -96, 26, 34), LIGHT, 0.9, 10)
    for s in (-1, 1):
        if curl:
            f.limb([(s * 26, -66), (s * 50, -50), (s * 56, -30)], (20, 14), 90 - s * 50, 1.15, pad=True)
            f.limb([(s * 38, -116), (s * 66, -114), (s * 80, -124)], (15, 13), -90 + s * 50, pad=True)
        else:
            f.limb([(s * 32, -118), (s * 46 + swing * 0.3, -96), (s * 40 + swing * 0.6, -76)], (15, 13), 90)
    ears = ((-26 + swing * 0.8, -40), (26 + swing * 0.8, 40))
    f.head(0, -182, "front", 0, eyes, "o" if not curl else "wavy", ears=ears)
    return f


def lying(eyes, wave):
    """仰面躺着，头在右边。"""
    f = Fig()
    f.tail(-122, -34)
    f.limb([(-74, -66), (-104, -98 - wave), (-118, -124 - wave)], (20, 14), -110, 1.15, root=0)
    f.limb([(6, -96), (0, -132), (-6 + wave, -152)], (15, 13), -95, root=0)
    f.blob([ellipse(-40, -56, 82, 54, 4)], smooth=5)
    f.glow(ellipse(-38, -62, 44, 26), LIGHT, 0.9, 10)
    f.limb([(-88, -46), (-126, -58 + wave), (-144, -76 + wave)], (22, 14), -130, 1.2, pad=True)
    f.head(66, -84, "front", 78, eyes, "laugh", blush=0.8, k=0.94, ears=((-8, -20), (20, 30)))
    f.limb([(-8, -76), (-24, -108), (-36 + wave, -122)], (16, 13), -115, pad=True)
    return f


def scoot(i):
    """坐在地上，两脚朝前，一下一下往前蹭。"""
    lean = (0, 8, 4, -4)[i]
    f = Fig()
    f.tail(-88, -26)
    f.limb([(16, -34), (56, -36 + lean), (84, -32)], (18, 14), -40, 1.2, root=0)
    f.blob([ellipse(-24, -68, 58, 66, 6 + lean * 0.6)], smooth=5)
    f.glow(ellipse(4, -74, 22, 34), LIGHT, 0.9, 9)
    f.limb([(-46, -90), (-72, -52), (-76 + lean, -15)], (16, 13), 130)
    f.limb([(-14, -34), (28, -34 + lean * 0.5), (60, -22)], (22, 15), -50, 1.25, pad=True)
    f.limb([(12, -92), (44, -86 + lean), (66 - lean, -92 + lean)], (15, 13), -20)
    f.head(6 + lean, -160 + abs(lean) * 0.6, "q", (0, 4, -3, -5)[i], ("half", "half", "happy", "happy")[i], ("flat", "wavy", "smile", "laugh")[i], ears=("up", "low", "up", "up")[i])
    return f


def big_belly(kind):
    f = Fig()
    f.tail(-90, -24)
    if kind == 0:
        f.blob([ellipse(-8, -74, 80, 73)], smooth=5)
        f.glow(ellipse(8, -66, 46, 44), LIGHT, 0.9, 14)
        for x, r in ((-38, -8), (46, 8)):
            f.foot(x, -15, r, sole=True)
        f.head(-6, -176, "q", -4, "half", "wavy", blush=0.7, k=0.92, ears="low")
        f.limb([(-56, -108), (-44, -82), (-16, -78)], (15, 13), 10)
        f.limb([(58, -112), (64, -92), (46, -80)], (15, 13), 140)
    else:
        f.blob([ellipse(0, -72, 84, 70, -12)], smooth=5)
        f.glow(ellipse(14, -70, 48, 42), LIGHT, 0.9, 14)
        f.foot(20, -18, -24, sole=True)
        f.foot(86, -48, -44, sole=True)
        f.head(-36, -164, "q", -16, "happy", "laugh", blush=0.85, k=0.92)
        f.limb([(-54, -98), (-38, -72), (-10, -74)], (15, 13), 10)
        f.limb([(38, -122), (52, -104), (36, -90)], (15, 13), 130)
    return f


def ball(i):
    """团成一团，按 45 度一张转着滚。"""
    f = Fig((0, -115, 45 * i))
    f.blob([ellipse(0, -115, 106, 106)], fur=1.2)
    f.tail(-84, -52, 20)
    f.foot(26, -36, -14, 1.1)
    f.limb([(46, -92), (30, -66), (4, -62)], (16, 13), 170)
    f.head(24, -132, "q", 26, "happy", "smile", k=0.82, ears=((-66, -50), (-78, -66)))
    return f


def up_reach(s, high):
    """站起来够头顶的光标。s 是哪只手，high 为真时伸到底。"""
    f = Fig()
    f.blob([ellipse(0, -86, 50, 68), ellipse(-22, -44, 32, 34), ellipse(22, -44, 32, 34)], smooth=5)
    f.glow(ellipse(0, -90, 26, 40), LIGHT, 0.9, 10)
    for q in (-1, 1):
        f.foot(q * 36, -14, q * 8, 0.95)
    f.limb([(-s * 34, -116), (-s * 48, -94), (-s * 40, -72)], (15, 13), 90)
    f.head(-s * 10, -184, "front", -s * 7, "open", "laugh", look=(s * 5, -7), k=0.92, ears=((-14, -8), (14, 8)) if not high else ((-12, -14), (12, 14)))
    if high:
        f.limb([(s * 38, -122), (s * 88, -158), (s * 98, -222)], (16, 14), -90, pad=True)
    else:
        f.limb([(s * 38, -118), (s * 84, -132), (s * 100, -160)], (16, 14), -90 + s * 10, pad=True)
    return f


def pat_down(s, hit):
    f = sit(arms="right" if s < 0 else "left", hy=8 if hit else 0, look=(s * 2, 7))
    if hit:
        f.limb([(s * 30, -90), (s * 32, -50), (s * 16, -17)], (16, 14), 90, 1.1)
    else:
        f.limb([(s * 38, -84), (s * 72, -92), (s * 82, -120)], (16, 14), -90 + s * 8, pad=True)
    return f


HOPS = [  # 身体、头、后腿、前腿、头歪、脚的方向、耳朵
    ((-26, -88, 78, 46, -12), (54, -142), [(-72, -76), (-112, -58), (-146, -36)], [(34, -80), (76, -72), (108, -56)], -4, (155, 20), "wind"),
    ((-20, -94, 78, 46, -4), (58, -142), [(-68, -86), (-110, -80), (-142, -64)], [(38, -78), (76, -58), (98, -36)], 2, (165, 40), "wind"),
    ((-20, -80, 76, 48, 8), (52, -134), [(-64, -74), (-88, -50), (-78, -28)], [(38, -64), (58, -38), (66, -14)], 6, (100, 20), "back"),
    ((-22, -66, 74, 52, 6), (44, -134), [(-58, -52), (-38, -28), (-12, -15)], [(34, -58), (48, -34), (52, -14)], 5, (5, 10), ((-34, -20), (-20, -20))),
    ((-28, -62, 74, 52, -8), (38, -138), [(-62, -46), (-50, -24), (-26, -15)], [(26, -62), (40, -36), (44, -14)], 0, (5, 10), "up"),
    ((-28, -74, 76, 50, -22), (38, -156), [(-70, -52), (-70, -30), (-56, -15)], [(26, -86), (52, -66), (64, -46)], -6, (20, 40), ((-40, -14), (-26, -16))),
    ((-28, -86, 78, 48, -22), (44, -162), [(-74, -64), (-98, -42), (-106, -17)], [(30, -96), (68, -90), (94, -84)], -8, (100, 0), "back"),
]


def build(name):
    n = int(name[-1]) if name[-1].isdigit() and "34" not in name else 0
    clip = re.sub(r"_\d$", "", name)
    if clip == "run_side":
        b, h, hind, fore, tilt, foot, ears = HOPS[n]
        return leap(b, h, hind, fore, tilt, foot=foot, ears=ears, mouth="laugh" if n in (0, 1, 6) else "flat")
    if clip in ("run_down", "run_up"):
        return hop_front(n, clip == "run_up")
    if clip == "held":
        return held((-22, 0, 22, 0)[n], ("open", "squint", "open", "squint")[n], n == 3)
    if clip == "scoot":
        return scoot(n)
    if clip == "ball":
        return ball(n)
    if clip == "belly":
        return lying("happy", (0, 9)[n])
    if clip == "pat_down":
        return pat_down(-1 if n < 2 else 1, n % 2)
    if clip == "pat_up":
        return up_reach(-1 if n < 2 else 1, n % 2)
    if clip == "pat_side":
        arm = [([(24, -86), (74, -86), (108, -112)], -60, 1.0, True), ([(24, -84), (74, -58), (116, -34)], 20, 1.0),
               ([(28, -90), (88, -104), (120, -146)], -70, 1.0, True), ([(28, -90), (100, -100), (176, -132)], -20, 1.0, True)][n]
        return side("open", "smile", (0, 5, -4, 0)[n], arm=arm, look=((3, 0), (4, 6), (4, -5), (5, 0))[n])
    if clip == "pet":
        return side("happy", "smile", (-7, -12)[n], head=((14, -160), (8, -160))[n], blush=0.85, ears=("low", ((-62, -50), (40, 40)))[n])
    if clip == "lick":  # 猫舔嘴，兔子啃胡萝卜；猫舔爪，兔子洗脸
        if n < 2:
            f = side(("open", "happy")[n], "chew", (4, 1)[n], blush=0.7, look=(2, 4), arm=([(4, -84), (6, -74), (20, -72)], 0))
            f.carrot(66, -88, 28, n)
            f.limb([(22, -76), (38, -66), (52, -78)], (14, 13), -30)
            return f
        f = side(("half", "blink")[n - 2], "flat", (4, 8)[n - 2], arm=([(14, -86), (62, -84), (70, -124)], -100), ears="low")
        f.limb([(6, -84), (-16, -98), ((-2, -128), (6, -146))[n - 2]], (15, 14), -80)
        return f
    if clip == "groom":  # 0、1 把耳朵拉下来洗，2、3 后腿挠耳朵后面
        if n < 2:
            f = side(("half", "happy")[n], "blep", (2, 5)[n], arm=([(14, -84), (56, -80), (84, -112 - 8 * n)], -70), ears=((-10, -6), (34, 100)))
            f.limb([(24, -80), (72, -84), (100, -136 + 12 * n)], (15, 13), -70)
            return f
        f = side(("half", "squint")[n - 2], "smile", (-14, -18)[n - 2], hind=False, head=(16, -156), ears=((-40, -40), (4, 8)))
        f.limb([(-34, -44), (-78, -70 - 6 * n), (-70 + (n - 2) * 10, -118 - (n - 2) * 10)], (24, 15), -70, 1.25, pad=True)
        return f
    if clip == "hot":
        if n == 2:
            f = flat("sad", "pant", 4)
            f.drop(8, -142), f.drop(-8, -114, 0.8)
            return f
        if n == 3:
            return side("happy", "laugh", -6)
        f = side(("sad", "half")[n], "pant", (4, 2)[n], head=((22, -154), (22, -158))[n], ears="droop")
        f.drop(-54, -210 + n * 12), f.drop(-70, -184 + n * 10, 0.8)
        return f
    if clip == "full":
        if n < 2:
            return big_belly(n)
        return side("half", "frown", 10, head=(24, -148), ears="droop") if n == 2 else side("open", "smile", -2, head=(20, -164), ears="perk")
    if clip == "tilt":
        return sit("spark", "laugh", (-9, 9)[n], hx=(-4, 4)[n], arms="chest", blush=0.8)
    if clip == "shy":
        return sit("squint" if n == 0 else ("spark", "squint"), "wavy", 0, hy=14, arms=("face", "peek")[n], blush=1.0, ears="droop")
    if clip == "puff":  # 吓得整只炸毛
        f = Fig(fluff=2.6)
        f.blob([ellipse(0, -74, 80 - n * 5, 74 - n * 3)], smooth=5)
        for s in (-1, 1):
            f.foot(s * 48, -14, s * 10)
            f.limb([(s * 56, -92), (s * 88, -106), (s * 100, -128 + n * 12)], (15, 13), -90 + s * 40, pad=True)
        f.head(0, -160, "front", 0, "white", ("open", "wavy")[n], ears=(((-14, 0), (14, 0)), ((-4, 2), (4, -2)))[n])
        return f
    if clip == "teary":
        f = sit("teary", "wavy" if n else "frown", 0, hy=8, arms="chest", blush=0.7, ears="droop")
        if n:
            for s in (-1, 1):
                f.drop(s * 52, -122, 1.1), f.drop(s * 58, -100, 0.85)
        return f
    if clip == "jitome":
        return sit("half", "flat", (-3, 3)[n], look=((-6, 4), (6, 4))[n], ears="tip" if n else ((-22, -105), (10, 5)))
    if clip == "tsun":
        if n == 0:
            return side("blink", "frown", -10, "side", head=(8, -162), blush=0.85)
        return side("half", "frown", -4, head=(10, -160), blush=0.85, look=(5, 3), ears="tip")
    if clip == "glance":
        if n == 0:
            return side(view="backq", head=(14, -160), tilt=3)
        return side("smug", "smile", 4, head=(14, -160), look=(4, 2), blush=0.7)
    if clip == "hug":
        f = Fig()
        f.tail(-118, -40)
        f.limb([(-74, -48), (-104, -76), (-116, -98 - n * 9)], (20, 14), -120, 1.15, root=0)
        f.blob([ellipse(-36, -58, 74, 54, (14, -10)[n])], smooth=5)
        f.glow(ellipse(-30, -60, 40, 28), LIGHT, 0.9, 10)
        f.limb([(-54, -34), (-90, -28), (-112, -38)], (22, 14), -160, 1.2, pad=True)
        f.head(36, -116, "front", (16, 26)[n], ("spark", "happy")[n], "laugh", blush=0.9, k=0.94)
        f.limb([(-20, -92), (-46, -122), (-60 - n * 9, -144)], (16, 13), -115, pad=True)
        f.limb([(32, -52), (78, -42), (114, -58 - n * 12)], (16, 13), -30, pad=True)
        return f
    if clip == "pounce":
        if n == 0:
            return low("wide", "flat", 2, head=(48, -104), look=(4, 3), ears="perk")
        if n == 1:
            return low("wide", "smile", -2, head=(44, -100), body=(-28, -56, 78, 50, 2), look=(4, 3))
        if n == 2:
            return leap((-26, -100, 78, 46, -12), (54, -160), [(-74, -86), (-116, -64), (-150, -40)], [(38, -96), (86, -94), (118, -82)], -6, "wide", "laugh", foot=(155, 10), ears="wind")
        f = low("open", "laugh", 4, head=(38, -108), arm=False, look=(5, 5))
        f.limb([(26, -56), (64, -40), (88, -16)], (16, 14), 5)
        return f
    if clip == "arch":  # 伸懒腰
        if n == 0:
            return low("half", "flat", 4, head=(46, -104), ears="low")
        if n == 1:
            f = Fig()
            f.tail(-86, -104)
            f.limb([(-36, -84), (-62, -48), (-50, -15)], (19, 14), 0, 1.1, root=0)
            f.limb([(52, -74), (62, -44), (64, -14)], (15, 12), 0, root=0)
            f.blob([ellipse(-10, -104, 74, 48, -4)], smooth=5)
            f.limb([(-42, -90), (-50, -48), (-32, -15)], (24, 15), 0, 1.15)
            f.limb([(26, -80), (34, -44), (36, -14)], (17, 13), 0)
            f.head(56, -130, "q", 8, "squint", "wavy", k=0.94, ears="back")
            return f
        if n == 2:
            f = Fig()
            f.tail(-116, -84)
            f.limb([(-74, -66), (-94, -40), (-80, -15)], (20, 14), 0, 1.1, root=0)
            f.limb([(72, -42), (108, -24), (132, -13)], (15, 12), 0, root=0)
            f.blob([ellipse(-34, -64, 84, 44, 12), ellipse(-72, -72, 42, 38)], smooth=5)
            f.limb([(-68, -62), (-72, -36), (-50, -15)], (24, 15), 0, 1.15)
            f.head(48, -96, "q", 4, "happy", "open", k=0.94, ears="back")
            f.limb([(36, -40), (72, -20), (100, -14)], (16, 13), 0)
            return f
        return side("happy", "smile", -3, head=(22, -162))
    if clip == "dash":  # 急刹：先往后仰，再一屁股坐下
        if n < 2:
            return leap(((-28, -74, 68, 50, -28), (-32, -68, 66, 52, -32))[n], ((12, -156), (2, -152))[n],
                        ([(-56, -46), (-36, -24), (-4, -15)], [(-54, -40), (-22, -22), (14, -15)])[n],
                        ([(20, -84), (56, -50), (72, -16)], [(16, -78), (50, -42), (66, -15)])[n],
                        (-10, -12)[n], "wide", ("o", "wavy")[n], foot=(5, 15), ears=((20, 30), (34, 34)))
        f = Fig()
        f.tail(-88, -24)
        f.limb([(12, -34), (64, -44), (98, -58 - 8 * (n - 2))], (18, 14), -50, 1.2, root=0)
        f.blob([ellipse(-26, -66, 60, 64, -10)], smooth=5)
        f.glow(ellipse(-2, -74, 24, 34), LIGHT, 0.9, 9)
        f.limb([(-52, -84), (-84, -50), (-90, -15)], (16, 13), 140)
        f.limb([(-14, -32), (36, -26), (72, -24)], (22, 15), -40, 1.25, pad=True)
        f.head(-4, -160, "q", (-10, -7)[n - 2], ("wide", "happy")[n - 2], ("o", "laugh")[n - 2], ears=(((-30, -30), (30, 30)), "up")[n - 2])
        f.limb([(12, -92), (54, -100), (84, -120)], (15, 13), -60, pad=True)
        return f
    if clip == "trip":  # 绊倒，脸着地
        if n == 0:
            return leap((-28, -96, 74, 46, 10), (48, -122), [(-70, -96), (-108, -90), (-132, -68)], [(28, -72), (52, -42), (48, -16)], 14, "wide", "o", foot=(160, 60), ears=((-20, -20), (0, -10)))
        if n == 1:
            return leap((-34, -118, 74, 46, 34), (46, -106), [(-76, -142), (-110, -170), (-126, -196)], [(6, -76), (18, -42), (22, -15)], 34, "white", "o", foot=(-120, 40), far=(20, 8), ears=((-40, -30), (-14, -20)))
        return flat(("squint", "dizzy")[n - 2], ("wavy", "flat")[n - 2], (6, 0)[n - 2])
    if clip == "jump":
        if n == 0:
            return low("open", "smile", -4, head=(44, -110))
        if n == 1:
            return leap((-18, -128, 72, 48, -44), (42, -214), [(-60, -88), (-84, -50), (-100, -17)], [(24, -150), (68, -164), (92, -190)], -12, "open", "laugh", foot=(110, -40))
        if n == 2:
            return leap((-20, -98, 72, 48, -12), (42, -172), [(-62, -82), (-84, -52), (-74, -27)], [(28, -94), (60, -74), (70, -54)], -4, "happy", "laugh", foot=(80, 50))
        return low("happy", "smile", 4, head=(46, -98), ears="low")
    if clip == "squat":  # 使劲
        return low(("squint", "grumpy")[n], ("wavy", "frown")[n], (0, 5)[n], head=((34, -136), (38, -124))[n], body=((-26, -66, 64, 58, -18), (-28, -60, 70, 54, -14))[n], blush=0.95, ears=("low", "droop")[n])
    return {
        "sit_front": lambda: sit(),
        "face_blink": lambda: sit("blink"),
        "sit_34": lambda: side(),
        "sit_34_blink": lambda: side("blink"),
        "sit_side": lambda: side(view="side", head=(6, -160)),
        "sit_side_blink": lambda: side("blink", view="side", head=(6, -160)),
        "rest_loaf": lambda: low(),
        "rest_loaf_blink": lambda: low("blink"),
        "rest_drowsy": lambda: low("half", "flat", 4, head=(46, -92), ears="low"),
        "rest_sleep": lambda: low("sleep", "smile", 7, head=(48, -70), arm=False, ears="back"),
        "face_happy": lambda: sit("happy", "laugh", blush=0.8),
        "face_surprised": lambda: sit("white", "o", ears="perk"),
        "face_curious": lambda: sit("wide", "flat", 8, hx=4, ears="tip"),
        "face_sleepy": lambda: sit("half", "flat", 0, hy=10, ears="low"),
        "face_yawn": lambda: sit("happy", "open", 0, hy=-2),
        "face_dizzy": lambda: sit("dizzy", "wavy", -8, ears="low"),
        "face_grumpy": lambda: sit("grumpy", "frown", 0, hy=6, ears="low"),
        "look_back": lambda: side("sad", "flat", -4, head=(6, -160), look=(-5, 1), ears="droop"),
        "innocent": lambda: side("smug", "smile", -4, head=(14, -162), look=(4, -2), blush=0.75),
        "back": lambda: sit(view="back"),
        "back_34": lambda: side(view="backq", head=(12, -160)),
    }[name]()


# 眼睛会动的几张：眼球画在脸上，瞳孔单独一层
EYED = {
    "sit_front": lambda layer: sit(layer=layer),
    "sit_34": lambda layer: side(layer=layer),
    "sit_side": lambda layer: side(view="side", head=(6, -160), layer=layer),
    "rest_loaf": lambda layer: low(layer=layer),
    "face_curious": lambda layer: sit("wide", "flat", 8, hx=4, ears="tip", layer=layer),
}


class Pupils(Fig):
    """同一个姿势只留下眼珠。"""

    drawing = False

    def blob(self, *a, **kw):
        pass

    def glow(self, *a, **kw):
        pass

    def ear(self, *a, **kw):
        pass

    def paint(self, *a, **kw):
        if self.drawing:
            super().paint(*a, **kw)

    def pupil(self, *a):
        self.drawing = True
        super().pupil(*a)
        self.drawing = False


def save(a, path):
    """裁掉空白存盘，返回左上角相对脚底中点的位置和文件大小。"""
    a[a[..., 3] < 10] = 0
    keep = a[..., 3] > 0
    # 每个颜色分量留 6 位，和 pack.py 一样
    q = np.minimum((a.astype(int) + 2) // 4 * 4, 255).astype(np.uint8)
    q[a[..., 3] >= 250, 3] = 255
    q[~keep] = 0
    ys, xs = np.where(keep.any(1))[0], np.where(keep.any(0))[0]
    assert ys[0] > 0 and xs[0] > 0 and ys[-1] < H - 1 and xs[-1] < W - 1, f"{path.stem} 画出界了"
    box = (int(xs[0]), int(ys[0]), int(xs[-1]) + 1, int(ys[-1]) + 1)
    Image.fromarray(q).crop(box).save(path, optimize=True)
    return box[0] - FEET[0], box[1] - FEET[1], path.stat().st_size


def render(name):
    global Fig
    if name.endswith("_eyes"):
        whole, Fig = Fig, Pupils
        try:
            a = EYED[name[:-5]](None).finish()
        finally:
            Fig = whole
    elif name in EYED:
        a = EYED[name]("face").finish()
    else:
        a = build(name).finish()
    return name, *save(a, OUT / f"{name}.png")


def tray():
    """托盘图标只画头，耳朵缩短一点，缩到 16 像素也认得出。"""
    f = Fig()
    f.head(0, -150, blush=0.7, ears=((-14, -6), (14, 6)))
    im = Image.fromarray(f.finish())
    box = im.getbbox()
    side_len = max(box[2] - box[0], box[3] - box[1]) + 8
    cx, cy = (box[0] + box[2]) // 2, (box[1] + box[3]) // 2
    left, top = cx - side_len // 2, cy - side_len // 2
    im.crop((left, top, left + side_len, top + side_len)).resize((256, 256), Image.LANCZOS).save(CRATE / "assets/tray_rabbit.png", optimize=True)


def main():
    # 名字和顺序直接取自猫的帧表，保证两边一一对应
    order = re.findall(r"assets/frames/(\w+)\.png", (CRATE / "src/frames.rs").read_text(encoding="utf-8"))
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.png"):
        old.unlink()
    with cf.ProcessPoolExecutor() as pool:
        done = list(pool.map(render, order))
    tray()
    rows = [f'        (include_bytes!("../assets/rabbit/{n}.png"), {x}, {y}),' for n, x, y, _ in done]
    (CRATE / "src/rabbit_frames.rs").write_bytes((
        "//! 由 s2-assets/tools/rabbit.py 生成，不要手改。\n\n"
        "/// 兔子的每一帧，格式和顺序同 `frames::frames`。\n"
        "#[rustfmt::skip]\n"
        "#[inline(never)]\n"
        "pub fn frames() -> &'static [(&'static [u8], i32, i32)] {\n"
        "    &[\n" + "\n".join(rows) + "\n    ]\n}\n").encode())
    print(len(done), "帧，共", sum(d[3] for d in done) // 1024, "KB")


if __name__ == "__main__":
    main()

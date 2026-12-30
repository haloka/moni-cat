"""青蛙素材：全部用代码画，不需要参考图。直接写进 moni-core，并生成 frog_frames.rs。

用法: uv run --with numpy --with pillow --with scipy python frog.py

简笔画风：亮绿平涂、粗黑线、豆豆眼、一字嘴，头和身子连成一团。
帧名、顺序和猫（pack.py 的 ORDER）完全一样，所以动作规则两边共用。
坐标是素材像素：脚底中点为原点，往右为正、往上为负，坐高 300，侧面一律朝右画。
"""
import concurrent.futures as cf
import math
import pathlib
import re

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

CRATE = pathlib.Path(__file__).resolve().parent.parent.parent / "crates/moni-core"
OUT = CRATE / "assets/frog"
SS = 2                      # 先画两倍大再缩小，边缘才平滑
W, H = 640, 540
FEET = (320, 430)
LINE = 12.0                 # 外轮廓的粗细
PEN = 4.6                   # 脸上和身上线条的半径

SKIN = (128, 250, 90)
INK = (8, 10, 8)
WHITE = (255, 255, 255)
PINK, BLUSH, MOUTH = (255, 130, 140), (255, 150, 130), (130, 34, 46)


def ellipse(cx, cy, rx, ry, rot=0.0, n=72):
    t = np.linspace(0, 2 * math.pi, n, endpoint=False)
    return move(np.stack([np.cos(t) * rx, np.sin(t) * ry], 1), cx, cy, rot)


def move(pts, x, y, rot=0.0, scale=1.0):
    r = math.radians(rot)
    c, s = math.cos(r) * scale, math.sin(r) * scale
    p = np.asarray(pts, float)
    return np.stack([p[:, 0] * c - p[:, 1] * s + x, p[:, 0] * s + p[:, 1] * c + y], 1)


def curve(pts, n=14):
    """过这些点的平滑曲线（Catmull-Rom）。"""
    p = np.asarray(pts, float)
    if len(p) < 3:
        return p
    p = np.vstack([2 * p[0] - p[1], p, 2 * p[-1] - p[-2]])
    out = []
    for a, b, c, d in zip(p, p[1:], p[2:], p[3:]):
        for t in np.linspace(0, 1, n, endpoint=False):
            out.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t**2 + (3 * b - a - 3 * c + d) * t**3))
    return np.array(out + [p[-2]])


def around(mask, pad):
    ys, xs = np.where(mask.any(1))[0], np.where(mask.any(0))[0]
    return np.s_[max(ys[0] - pad, 0):ys[-1] + pad + 1, max(xs[0] - pad, 0):xs[-1] + pad + 1]


class Fig:
    """一张画，先画的在后面。头、身子、大腿并成一团，只描外轮廓；四肢各自描边，根部和身子连通。"""

    def __init__(self, turn=None):
        self.px = np.zeros((H * SS, W * SS, 4), np.float32)
        self.turn = turn    # (圆心x, 圆心y, 角度)：整张画绕着转，只给滚成的球用
        self.solid = np.zeros((H * SS, W * SS), bool)
        self.core = np.zeros((H * SS, W * SS), bool)
        self.limbs = np.zeros((H * SS, W * SS), bool)   # 盖在身子上面的四肢
        self.trunk = None                               # 身子中心和粗细，头接上来时用

    def _dev(self, pts):
        pts = np.asarray(pts, float)
        if self.turn:
            cx, cy, a = self.turn
            pts = move(pts - (cx, cy), cx, cy, a)
        return [((x + FEET[0]) * SS, (y + FEET[1]) * SS) for x, y in pts]

    def mask(self, polys=(), strokes=()):
        """polys 是多边形；strokes 是 (点, 半径)，半径可以每个点不同。"""
        im = Image.new("L", (W * SS, H * SS), 0)
        d = ImageDraw.Draw(im)
        for p in polys:
            d.polygon(self._dev(p), fill=255)
        for pts, r in strokes:
            dev = np.array(self._dev(pts))
            rs = np.broadcast_to(np.asarray(r, float), (len(dev),)) * SS
            for (x, y), q in zip(dev, rs):
                d.ellipse((x - q, y - q, x + q, y + q), fill=255)
            for a, b, ra, rb in zip(dev, dev[1:], rs, rs[1:]):
                v = b - a
                n = np.array([-v[1], v[0]]) / max(np.hypot(*v), 1e-6)
                d.polygon([tuple(a + n * ra), tuple(b + n * rb), tuple(b - n * rb), tuple(a - n * ra)], fill=255)
        return np.asarray(im) > 127

    def _ink(self, shape, where, line=LINE):
        """在 where 范围里重画 shape：里面平涂，边上一圈黑线。"""
        box = around(where, 2)
        d = ndimage.distance_transform_edt(np.pad(shape[box], 1))[1:-1, 1:-1] / SS
        edge = np.clip(line - d + 0.5, 0, 1)[..., None]
        rgb = (np.array(SKIN) * (1 - edge) + np.array(INK) * edge) / 255
        a = (where & shape)[box][..., None].astype(np.float32)
        self.px[box] = self.px[box] * (1 - a) + np.dstack([rgb, np.ones(d.shape)]) * a

    def part(self, polys=(), strokes=(), smooth=7.0, line=LINE):
        """并进身子的一块。"""
        new = self.mask(polys, strokes)
        whole = self.core | new
        box = around(whole, 60)
        whole[box] = ndimage.gaussian_filter(whole[box].astype(np.float32), smooth * SS) > 0.5
        whole |= self.core
        near = np.zeros_like(new)
        box = around(new, 80)
        near[box] = ndimage.distance_transform_edt(~new[box]) <= (line + smooth * 2) * SS
        # 被并进里面的旧轮廓线要抹掉，但不能抹到盖在上面的四肢
        if self.core.any():
            box = around(self.core, 2)
            rim = ndimage.distance_transform_edt(self.core[box]) <= (line + 2) * SS
            near[box] |= rim & self.core[box] & ~self.limbs[box]
        self.limbs &= ~near
        self._ink(whole, near, line)
        self.core = whole
        self.solid |= whole

    def paint(self, rgb, polys=(), strokes=(), clip=None):
        """在已有的身体上涂颜色，不带描边。"""
        a = self.mask(polys, strokes)
        if clip is not None:
            a = a & clip
        self.px[a] = (*np.array(rgb) / 255, 1.0)

    def pen(self, pts, r=PEN, rgb=INK, clip=None):
        self.paint(rgb, strokes=[(pts, r)], clip=clip)

    def limb(self, pts, r=13, foot=None, size=1.0, pad=False):
        """一条圆头圆脑的腿或胳膊。foot 是脚往哪边伸（0 右，90 下）；pad 是脚底朝外，伸得长一点。"""
        pts = curve(pts)
        r = r * 1.8
        if not self.turn:       # 踩在地上的脚不陷进地里
            pts[:, 1] = np.minimum(pts[:, 1], 1 - r)
        strokes = [(pts, r)]
        end = pts[-1]
        if foot is not None:
            q = math.radians(foot)
            reach = (20 if pad else 15) * size
            tip = end + np.array([math.cos(q), math.sin(q)]) * reach
            tip[1] = min(tip[1], 1 - r) if not self.turn else tip[1]
            strokes.append(([end, tip], [r, r * 1.02]))
        m = self.mask(strokes=strokes)
        self._ink(m, m)
        self.solid |= m
        self.limbs |= m
        # 根部那圈黑线擦掉，和身子连成一片
        if self.core.any():
            box = around(self.core, 2)
            deep = np.zeros_like(m)
            deep[box] = ndimage.distance_transform_edt(self.core[box]) > LINE * SS
            self.paint(SKIN, [ellipse(*pts[0], r + 1, r + 1)], clip=deep)

    def body(self, cx, cy, rx, ry, rot=0.0):
        self.part([ellipse(cx, cy, rx, ry, rot)])
        self.trunk = (cx, cy, min(rx, ry) * 0.92)

    # ---- 头 ----

    def head(self, x, y, view="front", tilt=0.0, eyes="open", mouth="flat", blush=0.0, look=(0, 0), k=1.0, layer=None):
        """layer="face" 时不画眼珠，眼珠另存一层，由程序平移来看光标。"""
        at = lambda pts: move(pts, x, y, tilt, k)
        E = lambda *a: at(ellipse(*a))
        if view in ("q", "backq"):
            skull = [E(0, 0, 112, 78), E(16, 12, 104, 66)]
            bumps, face_x = [(-34, -58, 46), (72, -56, 43)], 24
        elif view == "side":
            skull = [E(-8, 0, 98, 78), E(24, 12, 96, 62)]
            bumps, face_x = [(34, -58, 46)], 72
        else:
            skull = [E(0, 0, 114, 78), E(0, 14, 110, 68)]
            bumps, face_x = [(-60, -58, 46), (60, -58, 46)], 0
        neck = []
        if self.trunk:          # 参考图里没有脖子：从身子到头连一段粗的
            tx, ty, tr = self.trunk
            neck = [([(tx, ty), (x, y)], [tr, 74 * k])]
        self.part(skull + [E(bx, by, r, r) for bx, by, r in bumps], neck)
        if "back" in view:
            return
        if blush:
            for sx in {"front": (-78, 78), "q": (-48, 88), "side": (38,)}[view]:
                self.paint(BLUSH, [at(ellipse(sx, -14, 15, 8))], clip=self.core)
        kinds = (eyes, eyes) if isinstance(eyes, str) else eyes
        for i, ((bx, by, _), kind) in enumerate(zip(bumps, kinds)):
            self._eye(at, bx + (6 if view != "front" else 0), by + 4, kind, -1 if i == 0 else 1, look, layer)
        self._mouth(at, mouth, view, face_x)

    def _eye(self, at, ex, ey, kind, side, look, layer):
        E = lambda dx, dy, rx, ry: at(ellipse(ex + dx, ey + dy, rx, ry))
        L = lambda pts: at(np.array(pts, float) + (ex, ey))
        arc = lambda up, w: L([(w * t, up * (1 - t * t) - up / 2) for t in np.linspace(-1, 1, 17)])
        if kind in ("blink", "sleep"):
            return self.pen(arc(7, 15))
        if kind == "happy":
            return self.pen(arc(-15, 16))
        if kind == "squint":
            return self.pen(L([(side * 13, -11), (-side * 11, 0), (side * 13, 11)]))
        if kind == "dizzy":
            t = np.linspace(0, 4.4 * math.pi, 80)
            r = 1 + t * 1.7
            return self.pen(L(np.stack([np.cos(t) * r, np.sin(t) * r], 1)), 3.2)
        if kind in ("white", "spark", "teary"):
            self.paint(INK, [E(0, 0, 28, 29)])
            if kind == "white":
                self.paint(WHITE, [E(0, 0, 21, 22)])
                self.paint(INK, [E(0, 1, 6, 6)])
            elif kind == "spark":
                star = [(0, -14), (4, -4), (14, 0), (4, 4), (0, 14), (-4, 4), (-14, 0), (-4, -4)]
                self.paint(WHITE, [L(np.array(star) + (-5, -5)), E(11, 12, 5, 5)])
            else:
                self.paint(WHITE, [E(-8, -9, 9, 9), E(10, 5, 5, 5)])
                self.paint((150, 225, 255), [E(0, 18, 17, 7)])
            return
        lx, ly = look
        # 眼皮：高度、往外的斜度
        lid = {"half": (-3, 0), "grumpy": (-6, -9), "sad": (-15, 8), "smug": (-4, 2)}.get(kind)
        clip = None
        if lid:
            h, slope = lid
            clip = self.mask([L([(-40, h + slope * -side * 2), (40, h + slope * side * 2), (40, 50), (-40, 50)])])
        if layer != "face":
            r = {"wide": 15, "half": 13, "smug": 13, "grumpy": 13}.get(kind, 11.5)
            self.pupil(E, lx, ly, r, clip)
        if lid:
            h, slope = lid
            self.pen(L([(-19, h - slope * side), (19, h + slope * side)]), 4)

    def pupil(self, E, lx, ly, r, clip=None):
        self.paint(INK, [E(lx, ly, r, r * 1.06)], clip=clip)

    def _mouth(self, at, kind, view, c):
        line = lambda pts: self.pen(at(curve([(c + x, y - 14) for x, y in pts])), clip=self.core)
        if kind == "smile":
            line([(-32, -4), (-16, 5), (0, 8), (16, 5), (32, -4)])
        elif kind == "flat":        # 不太直的一字嘴
            line([(-36, 0), (-14, 3), (10, 1), (36, 2)])
        elif kind == "frown":
            line([(-26, 9), (0, -3), (26, 9)])
        elif kind == "wavy":
            line([(-32, 3), (-20, -4), (-7, 5), (6, -4), (19, 5), (32, -2)])
        elif kind == "o":
            self.paint(INK, [at(ellipse(c, -4, 14, 16))])
            self.paint(MOUTH, [at(ellipse(c, -4, 7, 9))])
        elif kind in ("open", "laugh", "pant"):
            h, w = {"open": (46, 40), "laugh": (30, 32), "pant": (28, 32)}[kind]
            shape = lambda g: at([(c + (w + g) * math.cos(t), -20 - g + (h + 2 * g) * math.sin(t)) for t in np.linspace(0, math.pi, 30)])
            self.paint(INK, [shape(8)])
            self.paint(MOUTH, [shape(0)])
            self.paint(PINK, [at(ellipse(c, -20 + h * 0.95, w * 0.6, h * 0.42))], clip=self.mask([shape(0)]))
            if kind == "pant":
                self.tongue(at, [(c + 4, -4), (c + 8, 16), (c + 6, 32)], 14)
        elif kind == "blep":
            line([(-32, -4), (-16, 5), (0, 8), (16, 5), (32, -4)])
            self.tongue(at, [(c + 8, -4), (c + 9, 8)], 13)

    def tongue(self, at, pts, r=13):
        p = at(curve(pts))
        self.pen(p, r)
        self.pen(p, r - 6, PINK)

    def drop(self, x, y, k=1.0):
        """汗滴、眼泪。"""
        pts = np.array([(0, -15), (7, -1), (8, 6), (5, 11), (0, 13), (-5, 11), (-8, 6), (-7, -1)])
        self.paint(INK, [move(pts * 1.5, x, y, 0, k)])
        self.paint((150, 225, 255), [move(pts, x, y, 0, k)])

    def fly(self, x, y):
        """舌头要抓的小飞虫。"""
        for s in (-1, 1):
            self.paint(INK, [ellipse(x + s * 8, y - 12, 12, 8, -s * 40)])
            self.paint(WHITE, [ellipse(x + s * 8, y - 12, 7, 4, -s * 40)])
        self.paint(INK, [ellipse(x, y, 11, 10)])

    def finish(self):
        """缩回一倍大。返回未预乘的 RGBA。"""
        out = self.px.copy()
        out[..., :3] *= out[..., 3:]
        out = out.reshape(H, SS, W, SS, 4).mean((1, 3))
        al = out[..., 3:]
        rgb = np.where(al > 1e-4, out[..., :3] / np.maximum(al, 1e-4), 0)
        return (np.dstack([rgb, al]).clip(0, 1) * 255 + 0.5).astype(np.uint8)


# ---------------- 姿势 ----------------

def sit(eyes="open", mouth="flat", tilt=0.0, hx=0, hy=0, arms="down", layer=None, view="front", **kw):
    """正脸站着，两条小短腿，没有脖子。

    arms: down 一手搭肚子一手伸出去，left/right 只留这一边（另一只由调用的人画），face 捂脸，peek 露一只眼，chest 抱胸前。
    """
    f = Fig()
    if arms in ("down", "right", "none"):
        f.limb([(58, -108), (104, -94)], 11, 20, 0.7)
    if arms in ("none", "left"):
        f.limb([(-58, -108), (-104, -94)], 11, 160, 0.7)
    f.part([[(-86, -160), (86, -160), (90, -90), (88, -50), (66, -38), (-66, -38), (-88, -50), (-90, -90)]])
    for s in (-1, 1):
        f.limb([(s * 48, -62), (s * 50, -23)], 13, 90 - s * 90, 1.4)
    f.head(hx, -184 + hy, view, tilt, eyes, mouth, layer=layer, **kw)
    if arms == "down":
        f.pen(curve([(-52, -104), (-28, -98), (-16, -80), (-24, -64), (-42, -62)]), 5.5)
    if arms == "chest":
        for s in (-1, 1):
            f.limb([(s * 66, -104), (s * 44, -80), (s * 20, -88)], 11, 90 + s * 90, 0.3)
    if arms in ("face", "peek"):
        for s in (-1, 1):
            low_arm = arms == "peek" and s < 0
            f.limb([(s * 74, -92), (s * 88, -140), (s * 62, -178 if low_arm else -226)], 13, -90 - s * 12, 0.6)
    return f


def side(eyes="open", mouth="flat", tilt=0.0, view="q", head=(22, -184), arm=None, layer=None, **kw):
    """朝右站着。arm 是伸出去那条胳膊的走向；不给就一手搭在肚子上。"""
    f = Fig()
    f.limb([(54, -104), (102, -90)], 11, 20, 0.7)
    f.part([[(-78, -160), (86, -160), (88, -90), (84, -50), (62, -38), (-72, -38), (-92, -50), (-88, -90)]])
    for x in (44, -52):
        f.limb([(x, -62), (x, -23)], 13, 0, 1.6)
    f.head(*head, view, tilt, eyes, mouth, layer=layer, **kw)
    if arm is None and view != "backq":
        f.pen(curve([(-28, -104), (-4, -98), (8, -80), (0, -64), (-18, -62)]), 5.5)
    elif arm is not None:
        f.limb(arm[0], 12, *arm[1:])
    return f


def low(eyes="open", mouth="flat", tilt=0.0, head=(44, -118), body=(-34, -60, 92, 54, -14), view="q", layer=None, dy=0, arm=True, **kw):
    """朝右趴着。"""
    f = Fig()
    f.body(*body)
    f.part([ellipse(-76, -52, 54, 42, -22)])
    if arm:
        f.limb([(66, -62), (88, -34), (92, -11)], 11, 40, 0.85)
        f.limb([(20, -58), (34, -28), (42, -11)], 12, 40, 0.9)
    f.head(head[0], head[1] + dy, view, tilt, eyes, mouth, layer=layer, **kw)
    f.limb([(-62, -62), (-84, -44), (-78, -23)], 13, 0, 3.0)      # 后腿最后画，不然会被头的描边盖掉
    return f


def flat(eyes, mouth, tilt=0.0, **kw):
    """趴成一张饼，四肢摊开。"""
    f = Fig()
    f.limb([(-70, -30), (-130, -34), (-166, -12)], 12, 170)
    f.body(-44, -40, 104, 38, -3)
    f.limb([(-90, -30), (-128, -10), (-154, -9)], 12, 165)
    f.limb([(120, -40), (150, -22), (164, -11)], 11, 15, 0.9)
    f.head(76, -84, "q", tilt, eyes, mouth, k=0.94, **kw)
    f.limb([(12, -34), (20, -14), (34, -9)], 12, 10, 0.9)
    return f


def leap(body, head, hind, fore, tilt=0.0, eyes="open", mouth="smile", view="q", foot=(170, 40), far=(16, -8), pad=False, **kw):
    """朝右蹦的一瞬间。hind、fore 是近处后腿、前腿的走向。"""
    f = Fig()
    shift = lambda pts, d: [(x + d[0], y + d[1]) for x, y in pts]
    f.limb(shift(hind, far), 12, foot[0])
    f.limb(shift(fore, (far[0] + 14, far[1])), 11, foot[1], 0.85)
    f.body(*body)
    hip = hind[0]
    f.part([ellipse(hip[0], hip[1], 42, 32, body[4])])
    f.limb(hind, 13, foot[0], pad=pad)
    f.head(*head, view, tilt, eyes, mouth, **kw)
    f.limb(fore, 12, foot[1], 0.9)
    return f


def hop_front(phase, back):
    """迎面（或背对）蹦过来的 8 帧，前 4 帧和后 4 帧左右脚错开一点。"""
    lift = (4, 0, 26, 36)[phase % 4]
    squash = (2, 12, -6, -4)[phase % 4]
    lean = (-5, 5)[phase // 4] * (0.4 if phase % 4 in (0, 1) else 1)
    f = Fig()
    air = phase % 4 in (2, 3)
    for s in (-1, 1):
        if air:
            f.limb([(s * 50, -52 - lift), (s * 84, -34 - lift), (s * 74 + lean, -14 - lift * 0.6)], 12, 90 - s * 20, pad=back)
        else:
            f.limb([(s * 56, -36), (s * 80, -16), (s * 82, -9)], 12, 90 - s * 48)
        f.part([ellipse(s * 58, -46 - lift, 36, 32 - squash * 0.4, s * 25)])
    f.body(0, -76 - lift + squash * 0.6, 68 + squash * 0.6, 66 - squash * 0.6, 0)
    for s in (-1, 1):
        y = -100 - lift + squash
        if not back:
            if air:
                f.limb([(s * 42, y), (s * 66, y + 28), (s * 62, y + 48)], 11, 90 - s * 30, 0.8)
            else:
                f.limb([(s * 36, y), (s * 34, -50), (s * 28, -13)], 11, 90 - s * 8, 0.85)
    f.head(lean * 0.6, -190 - lift + squash, "back" if back else "front", lean * 0.5, "open", "laugh" if air else "flat")
    return f


def held(swing, eyes, curl=False):
    f = Fig()
    for s in (-1, 1):
        x = swing * 0.6
        if curl:
            f.limb([(s * 36, -72), (s * 74, -52), (s * 82, -30)], 12, 90 - s * 50, pad=True)
        else:
            f.limb([(s * 34, -74), (s * 48 + x * 0.6, -40), (s * 34 + x * 1.3, -8)], 12, 90 - x * 0.7)
    f.body(swing * 0.2, -116, 60, 66, -swing * 0.2)
    for s in (-1, 1):
        if curl:
            f.limb([(s * 46, -138), (s * 84, -136), (s * 104, -150)], 11, -90 + s * 50, 0.85, pad=True)
        else:
            f.limb([(s * 44, -138), (s * 60 + swing * 0.3, -112), (s * 54 + swing * 0.7, -88)], 11, 90, 0.8)
    f.head(0, -218, "front", 0, eyes, "o" if not curl else "wavy")
    return f


def lying(eyes, wave, blush=0.3):
    """仰面躺着，头在右边。"""
    f = Fig()
    f.limb([(-90, -70), (-128, -108 - wave), (-150, -140 - wave)], 12, -110, pad=True)
    f.limb([(10, -112), (0, -158), (-6 + wave, -180)], 11, -95, 0.85, pad=True)
    f.body(-44, -66, 88, 62, 4)
    f.part([ellipse(-96, -54, 42, 34, 30)])
    f.limb([(-104, -46), (-150, -58 + wave), (-172, -80 + wave)], 12, -140, pad=True)
    f.head(84, -112, "front", 82, eyes, "laugh", blush=blush, k=0.94)
    f.limb([(-6, -84), (-26, -120), (-40 + wave, -136)], 11, -115, 0.85, pad=True)
    return f


def scoot(i):
    """坐在地上，两脚朝前，一下一下往前蹭。"""
    lean = (0, 8, 4, -4)[i]
    f = Fig()
    f.limb([(10, -36), (70, -40 + lean), (104, -30)], 12, -40, pad=True)
    f.body(-34, -74, 66, 72, 6 + lean * 0.6)
    f.limb([(-60, -96), (-92, -52), (-98 + lean, -11)], 11, 120, 0.85)
    f.limb([(-26, -34), (30, -34 + lean * 0.5), (72, -20)], 14, -50, pad=True)
    f.head(4 + lean, -190 + abs(lean) * 0.6, "q", (0, 4, -3, -5)[i], ("half", "half", "happy", "happy")[i], ("flat", "wavy", "smile", "laugh")[i])
    f.limb([(6, -100), (52, -96 + lean), (84 - lean, -104 + lean)], 11, -20, 0.85)
    return f


def big_belly(kind):
    f = Fig()
    if kind == 0:
        f.body(-10, -84, 92, 84, 0)
        f.limb([(-70, -30), (-60, -14), (-44, -10)], 13, 40, pad=True)
        f.limb([(50, -26), (78, -18), (96, -12)], 13, 10, pad=True)
        f.head(-10, -214, "q", -4, "half", "wavy", blush=0.4, k=0.96)
        f.limb([(-62, -120), (-54, -88), (-22, -82)], 11, 10, 0.8)
        f.limb([(66, -130), (74, -106), (58, -92)], 11, 130, 0.75)
    else:
        f.body(0, -78, 98, 78, -14)
        f.limb([(-30, -28), (6, -16), (34, -18)], 13, -30, pad=True)
        f.limb([(70, -48), (112, -52), (136, -66)], 13, -40, pad=True)
        f.head(-44, -196, "q", -16, "happy", "laugh", blush=0.6, k=0.96)
        f.limb([(-66, -110), (-50, -78), (-18, -78)], 11, 15, 0.8)
        f.limb([(40, -140), (56, -120), (44, -104)], 11, 120, 0.75)
    return f


def ball(i):
    """团成一团，按 45 度一张转着滚。"""
    f = Fig((0, -115, 45 * i))
    f.part([ellipse(-54, -190, 36, 36), ellipse(26, -204, 36, 36), ellipse(0, -115, 115, 115)])
    for x, y in ((-52, -180), (24, -192)):
        f.pen([(x + 15 * t, y - 12 * (1 - t * t)) for t in np.linspace(-1, 1, 15)])
    f.pen(curve([(-42, -146), (-20, -138), (8, -148)]))
    f.limb([(84, -84), (56, -46), (14, -44)], 13, 180, 0.6)
    f.limb([(-84, -98), (-66, -74), (-40, -74)], 12, 0, 0.6)
    return f


def up_reach(s, high):
    """站起来够头顶的光标。s 是哪只手，high 为真时伸到底。"""
    f = Fig()
    for q in (-1, 1):
        f.limb([(q * 34, -56), (q * 52, -28), (q * 46, -10)], 13, 90 - q * 42)
    f.body(0, -100, 60, 76, 0)
    f.limb([(-s * 44, -130), (-s * 58, -104), (-s * 50, -82)], 11, 90 + s * 10, 0.8)
    if not high:
        f.limb([(s * 50, -138), (s * 96, -158), (s * 112, -186)], 12, -90 + s * 10, pad=True)
    f.head(-s * 10, -218, "front", -s * 7, "open", "laugh", look=(s * 8, -10), k=0.9)
    if high:
        f.limb([(s * 52, -138), (s * 112, -172), (s * 103, -238)], 12, -90, 0.95, pad=True)
    return f


def pat_down(s, hit):
    f = sit(arms="right" if s < 0 else "left", hy=8 if hit else 0, look=(s * 3, 12))
    if hit:
        f.limb([(s * 40, -100), (s * 44, -56), (s * 21, -16)], 12, 90, 1.0)
    else:
        f.limb([(s * 46, -100), (s * 84, -112), (s * 88, -146)], 12, -90 + s * 6, pad=True)
    return f


HOPS = [  # 身体、头、后腿、前腿、头歪、脚的方向
    ((-30, -98, 88, 48, -14), (70, -166), [(-84, -84), (-134, -62), (-176, -34)], [(40, -92), (92, -84), (128, -64)], -4, (150, 20)),
    ((-22, -104, 88, 48, -4), (74, -166), [(-78, -96), (-130, -92), (-170, -74)], [(44, -88), (92, -66), (118, -40)], 2, (165, 40)),
    ((-22, -88, 84, 52, 8), (66, -156), [(-74, -84), (-108, -56), (-96, -28)], [(44, -70), (72, -40), (80, -11)], 6, (110, 40)),
    ((-24, -74, 80, 56, 6), (52, -160), [(-70, -56), (-46, -20), (-16, -9)], [(38, -64), (58, -34), (60, -11)], 5, (20, 40)),
    ((-34, -66, 82, 56, -8), (46, -152), [(-78, -48), (-62, -18), (-34, -9)], [(28, -64), (46, -34), (50, -11)], 0, (20, 40)),
    ((-34, -80, 82, 54, -22), (46, -176), [(-84, -58), (-84, -28), (-70, -9)], [(30, -92), (62, -70), (76, -48)], -6, (40, 40)),
    ((-32, -94, 86, 50, -24), (56, -184), [(-88, -70), (-118, -42), (-128, -13)], [(36, -104), (84, -98), (112, -92)], -8, (95, 0)),
]


def build(name):
    n = int(name[-1]) if name[-1].isdigit() and "34" not in name else 0
    clip = re.sub(r"_\d$", "", name)
    if clip == "run_side":
        b, h, hind, fore, tilt, foot = HOPS[n]
        return leap(b, h, hind, fore, tilt, foot=foot, mouth="laugh" if n in (0, 1, 6) else "flat")
    if clip in ("run_down", "run_up"):
        return hop_front(n, clip == "run_up")
    if clip == "held":
        return held((-22, 0, 22, 0)[n], ("open", "squint", "open", "squint")[n], n == 3)
    if clip == "scoot":
        return scoot(n)
    if clip == "ball":
        return ball(n)
    if clip == "belly":
        return lying("happy", (0, 10)[n])
    if clip == "pat_down":
        return pat_down(-1 if n < 2 else 1, n % 2)
    if clip == "pat_up":
        return up_reach(-1 if n < 2 else 1, n % 2)
    if clip == "pat_side":
        arm = [([(20, -100), (76, -104), (110, -132)], -60, 1.0, True), ([(20, -98), (76, -66), (126, -36)], 20, 1.0),
               ([(30, -110), (98, -130), (128, -176)], -70, 1.0, True), ([(30, -110), (110, -124), (195, -156)], -20, 1.0, True)][n]
        return side("open", "smile", (0, 5, -4, 0)[n], arm=arm, look=((4, 0), (6, 10), (6, -8), (9, 0))[n])
    if clip == "pet":
        return side("happy", "laugh", (-7, -13)[n], head=((14, -190), (6, -190))[n], blush=0.5)
    if clip == "lick":  # 猫舔嘴，青蛙弹舌头抓萤火虫
        f = side(("open", "wide", "happy", "happy")[n], ("smile", "smile", "blep", "smile")[n], (0, -4, 0, 2)[n], look=(8, 0), blush=(0, 0, 0.3, 0.6)[n])
        if n < 2:
            at = lambda p: np.asarray(p, float)
            if n:
                f.tongue(at, [(54, -196), (116, -194), (180, -186)], 11)
            f.fly((186, 178)[n], (-196, -188)[n])
        return f
    if clip == "groom":  # 用手抹眼睛
        up = [([(16, -104), (72, -120), (86, -186)], -100, 0.9), ([(16, -104), (76, -140), (96, -236)], -100, 0.9),
              ([(8, -104), (-36, -128), (-20, -190)], -80, 0.9), ([(8, -104), (-40, -140), (-8, -238)], -80, 0.9)][n]
        return side((("half", "half"), ("happy", "blink"), ("half", "half"), ("blink", "happy"))[n], "flat" if n % 2 == 0 else "smile", (2, 6, -2, -6)[n], arm=up)
    if clip == "hot":
        if n == 2:
            f = flat("sad", "pant", 4)
            f.drop(20, -150), f.drop(6, -116, 0.8)
            return f
        if n == 3:
            return side("happy", "laugh", -6)
        f = side(("sad", "half")[n], "pant", (4, 2)[n], head=((24, -180), (24, -186))[n])
        f.drop(-52, -206 + n * 14), f.drop(-66, -172 + n * 10, 0.8)
        return f
    if clip == "full":
        if n < 2:
            return big_belly(n)
        return side("half", "frown", 10, head=(26, -176)) if n == 2 else side("open", "smile", -2, head=(22, -196))
    if clip == "tilt":
        return sit("spark", "laugh", (-10, 10)[n], hx=(-4, 4)[n], arms="chest", blush=0.5)
    if clip == "shy":
        return sit("squint" if n == 0 else ("spark", "squint"), "wavy", 0, hy=22, arms=("face", "peek")[n], blush=1.0)
    if clip == "puff":  # 猫炸毛，青蛙吓得整个鼓起来
        f = Fig()
        for s in (-1, 1):
            f.limb([(s * 60, -50), (s * 104, -40), (s * 118, -10 - 14 * (1 - n))], 12, 90 - s * 50)
        f.part([ellipse(0, -106, 118 - n * 8, 100 - n * 4)])
        for s in (-1, 1):
            f.limb([(s * 92, -130), (s * 136, -152), (s * 150, -180 + n * 16)], 11, -90 + s * 40, 0.9, pad=True)
        f.head(0, -218, "front", 0, "white", ("open", "wavy")[n])
        return f
    if clip == "teary":
        f = sit("teary", "wavy" if n else "frown", 0, hy=12, arms="chest", blush=0.3)
        if n:
            for s in (-1, 1):
                f.drop(s * 78, -196, 1.3), f.drop(s * 88, -168, 1.0)
        return f
    if clip == "jitome":
        return sit("half", "flat", (-3, 3)[n], look=((-9, 6), (9, 6))[n])
    if clip == "tsun":
        if n == 0:
            return side("blink", "frown", -12, "side", head=(8, -196), blush=0.7)
        return side("half", "frown", -4, head=(8, -192), blush=0.7, look=(9, 4))
    if clip == "glance":
        if n == 0:
            f = Fig()
            f.limb([(-40, -40), (-66, -20), (-78, -9)], 13, 130)
            f.limb([(36, -40), (62, -16), (80, -9)], 13, 40)
            f.body(-8, -78, 70, 68, 8)
            f.head(14, -192, "backq", 3)
            return f
        return side("smug", "smile", 4, head=(10, -190), look=(5, 3), blush=0.3)
    if clip == "hug":
        f = Fig()
        f.limb([(-86, -52), (-126, -88), (-146, -112 - n * 10)], 12, -120, pad=True)
        f.body(-40, -68, 84, 62, (14, -10)[n])
        f.limb([(-60, -30), (-100, -28), (-128, -40)], 13, -160, pad=True)
        f.limb([(-20, -110), (-50, -150), (-70 - n * 10, -178)], 11, -115, 0.9, pad=True)
        f.head(52, -150, "front", (18, 30)[n], ("spark", "happy")[n], "laugh", blush=0.8, k=0.94)
        f.limb([(34, -64), (92, -56), (136, -72 - n * 14)], 11, -30, 0.95, pad=True)
        return f
    if clip == "pounce":
        if n == 0:
            return low("wide", "flat", 2, head=(50, -124), look=(6, 4))
        if n == 1:
            return low("wide", "smile", -2, head=(44, -118), body=(-40, -64, 88, 56, -8), look=(6, 4))
        if n == 2:
            return leap((-30, -112, 90, 48, -12), (70, -190), [(-88, -98), (-140, -72), (-184, -42)], [(44, -110), (104, -108), (146, -92)], -6, "wide", "laugh", foot=(150, 10))
        f = low("open", "laugh", 4, head=(38, -124), arm=False, look=(8, 8))
        f.limb([(52, -58), (84, -40), (74, -13)], 11, 30, 0.85)
        f.limb([(30, -60), (76, -46), (102, -18)], 12, 5, 1.0)
        return f
    if clip == "arch":  # 伸懒腰
        if n == 0:
            return low("half", "flat", 4, head=(46, -122))
        if n == 1:
            f = Fig()
            f.limb([(-50, -96), (-86, -52), (-74, -10)], 14, 40)
            f.limb([(56, -84), (74, -48), (80, -11)], 12, 40, 0.9)
            f.body(-14, -128, 84, 52, -4)
            f.limb([(-46, -104), (-62, -54), (-44, -10)], 14, 40)
            f.head(66, -150, "q", 8, "squint", "wavy", k=0.94)
            f.limb([(28, -92), (40, -48), (44, -11)], 12, 40, 0.9)
            return f
        if n == 2:
            f = Fig()
            f.limb([(-86, -80), (-112, -44), (-98, -10)], 14, 30)
            f.body(-40, -76, 98, 46, 14)
            f.part([ellipse(-84, -92, 44, 36, 20)])
            f.limb([(-78, -76), (-88, -36), (-66, -10)], 14, 30)
            f.limb([(90, -50), (136, -28), (160, -12)], 11, 10, 0.9)
            f.head(60, -120, "q", 4, "happy", "open", k=0.96)
            f.limb([(40, -44), (88, -20), (120, -11)], 12, 10, 0.9)
            return f
        return side("happy", "smile", -3, head=(24, -196))
    if clip == "dash":  # 急刹：先往后仰，再一屁股坐下
        if n == 0:
            return leap((-34, -84, 78, 56, -30), (18, -190), [(-72, -52), (-46, -20), (-10, -9)], [(28, -100), (72, -56), (92, -13)], -10, "wide", "o", foot=(10, 20))
        if n == 1:
            return leap((-38, -76, 74, 60, -34), (6, -184), [(-66, -44), (-26, -18), (14, -9)], [(20, -90), (64, -46), (84, -12)], -12, "wide", "wavy", foot=(0, 20))
        f = Fig()
        f.limb([(10, -36), (80, -48), (122, -64 - 8 * (n - 2))], 12, -50, pad=True)
        f.body(-34, -72, 68, 70, -12)
        f.limb([(-64, -90), (-104, -52), (-112, -11)], 11, 130, 0.85)
        f.limb([(-26, -30), (40, -26), (86, -22)], 14, -40, pad=True)
        f.head(-8, -192, "q", (-12, -8)[n - 2], ("wide", "happy")[n - 2], ("o", "laugh")[n - 2])
        f.limb([(8, -104), (60, -118), (86, -146)], 11, -60, 0.9, pad=True)
        return f
    if clip == "trip":  # 绊倒，脸着地
        if n == 0:
            return leap((-34, -112, 84, 48, 10), (62, -150), [(-84, -112), (-132, -104), (-160, -78)], [(34, -84), (64, -46), (54, -13)], 14, "wide", "o", foot=(160, 60))
        if n == 1:
            return leap((-44, -142, 84, 48, 36), (56, -112), [(-96, -172), (-142, -208), (-160, -240)], [(10, -84), (24, -40), (30, -12)], 38, "white", "open", foot=(-120, 40), far=(24, 10))
        return flat(("squint", "dizzy")[n - 2], ("wavy", "flat")[n - 2], (6, 0)[n - 2])
    if clip == "jump":
        if n == 0:
            return low("open", "smile", -4, head=(44, -132))
        if n == 1:
            return leap((-22, -146, 82, 50, -44), (48, -252), [(-74, -96), (-104, -52), (-126, -12)], [(28, -176), (82, -196), (112, -226)], -14, "open", "laugh", foot=(110, -40), pad=False)
        if n == 2:
            return leap((-24, -110, 82, 52, -12), (50, -208), [(-76, -92), (-104, -52), (-92, -22)], [(34, -110), (72, -84), (84, -58)], -4, "happy", "laugh", foot=(100, 50))
        return low("happy", "smile", 4, head=(48, -118))
    if clip == "squat":  # 使劲
        return low(("squint", "grumpy")[n], ("wavy", "frown")[n], (0, 5)[n], head=((36, -166), (40, -152))[n], body=((-30, -78, 74, 66, -24), (-32, -72, 80, 62, -20))[n], blush=0.6)
    return {
        "sit_front": lambda: sit(),
        "face_blink": lambda: sit("blink"),
        "sit_34": lambda: side(),
        "sit_34_blink": lambda: side("blink"),
        "sit_side": lambda: side(view="side", head=(6, -188)),
        "sit_side_blink": lambda: side("blink", view="side", head=(6, -188)),
        "rest_loaf": lambda: low(head=(44, -134)),
        "rest_loaf_blink": lambda: low("blink", head=(44, -134)),
        "rest_drowsy": lambda: low("half", "flat", 4, head=(46, -112)),
        "rest_sleep": lambda: low("sleep", "smile", 9, head=(46, -92), arm=False),
        "face_happy": lambda: sit("happy", "laugh", blush=0.5),
        "face_surprised": lambda: sit("white", "o"),
        "face_curious": lambda: sit("wide", "flat", 9, hx=4),
        "face_sleepy": lambda: sit("half", "flat", 0, hy=16),
        "face_yawn": lambda: sit("happy", "open", 0, hy=-2),
        "face_dizzy": lambda: sit("dizzy", "wavy", -8),
        "face_grumpy": lambda: sit("grumpy", "frown", 0, hy=10),
        "look_back": lambda: side("sad", "flat", -4, head=(4, -188), look=(-10, 2)),
        "innocent": lambda: side("smug", "smile", -4, head=(14, -192), look=(6, -4), blush=0.4),
        "back": lambda: sit(view="back", arms="none"),
        "back_34": lambda: side(view="backq", head=(12, -190)),
    }[name]()


# 眼睛会动的几张：眼球画在脸上，瞳孔单独一层
EYED = {
    "sit_front": lambda layer: sit(layer=layer),
    "sit_34": lambda layer: side(layer=layer),
    "sit_side": lambda layer: side(view="side", head=(6, -188), layer=layer),
    "rest_loaf": lambda layer: low(head=(44, -134), layer=layer),
    "face_curious": lambda layer: sit("wide", "flat", 9, hx=4, layer=layer),
}


class Pupils(Fig):
    """同一个姿势只留下眼珠。"""

    def _ink(self, *a, **kw):
        pass

    def paint(self, *a, **kw):
        pass

    def pupil(self, E, lx, ly, r, clip=None):
        self.px[self.mask([E(lx, ly, r, r * 1.06)])] = (*np.array(INK) / 255, 1.0)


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
    a[a[..., 3] < 10] = 0
    keep = a[..., 3] > 0
    # 每个颜色分量留 6 位，和 pack.py 一样
    q = np.minimum((a.astype(int) + 2) // 4 * 4, 255).astype(np.uint8)
    q[a[..., 3] >= 250, 3] = 255
    q[~keep] = 0
    ys, xs = np.where(keep.any(1))[0], np.where(keep.any(0))[0]
    assert ys[0] > 0 and xs[0] > 0 and ys[-1] < H - 1 and xs[-1] < W - 1, f"{name} 画出界了"
    box = (int(xs[0]), int(ys[0]), int(xs[-1]) + 1, int(ys[-1]) + 1)
    path = OUT / f"{name}.png"
    Image.fromarray(q).crop(box).save(path, optimize=True)
    return name, box[0] - FEET[0], box[1] - FEET[1], path.stat().st_size


def tray():
    """托盘图标只画头，线条加粗，缩到 16 像素也认得出。"""
    f = Fig()
    f.part([ellipse(0, -96, 120, 80), ellipse(-62, -166, 52, 52), ellipse(62, -166, 52, 52)], line=17)
    f.paint(INK, [ellipse(s * 60, -156, 19, 21) for s in (-1, 1)])
    f.pen(curve([(-46, -100), (0, -94), (46, -98)]), 9)
    im = Image.fromarray(f.finish())
    x, y = FEET[0], FEET[1] - 117
    im.crop((x - 128, y - 128, x + 128, y + 128)).resize((256, 256), Image.LANCZOS).save(CRATE / "assets/tray_frog.png", optimize=True)


def main():
    # 名字和顺序直接取自猫的帧表，保证两边一一对应
    order = re.findall(r"assets/frames/(\w+)\.png", (CRATE / "src/frames.rs").read_text(encoding="utf-8"))
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.png"):
        old.unlink()
    with cf.ProcessPoolExecutor() as pool:
        done = list(pool.map(render, order))
    tray()
    rows = [f'        (include_bytes!("../assets/frog/{n}.png"), {x}, {y}),' for n, x, y, _ in done]
    (CRATE / "src/frog_frames.rs").write_bytes((
        "//! 由 s2-assets/tools/frog.py 生成，不要手改。\n\n"
        "/// 青蛙的每一帧，格式和顺序同 `frames::frames`。\n"
        "#[rustfmt::skip]\n"
        "#[inline(never)]\n"
        "pub fn frames() -> &'static [(&'static [u8], i32, i32)] {\n"
        "    &[\n" + "\n".join(rows) + "\n    ]\n}\n").encode())
    print(len(done), "帧，共", sum(d[3] for d in done) // 1024, "KB")


if __name__ == "__main__":
    main()

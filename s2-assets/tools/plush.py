"""测试蛙素材：全部用代码画，不需要参考图。直接写进 moni-core，并生成 plush_frames.rs。

用法: uv run --with numpy --with pillow --with scipy python plush.py

绿色毛绒玩偶，大头大白眼，像人一样用两条腿站着、走路、坐着。绒毛的画法用 rabbit.py 的。
帧名、顺序和猫（pack.py 的 ORDER）完全一样，所以动作规则两边共用。
坐标是素材像素（再统一乘 rabbit.SCALE）：脚底中点为原点，往右为正、往上为负，侧面一律朝右画。
"""
import concurrent.futures as cf
import math
import re

import numpy as np
from PIL import Image

import rabbit
from frog import CRATE, curve, ellipse, move

OUT = CRATE / "assets/plush"
GREEN = (74, 168, 54)
INK, WHITE, TONGUE, MOUTH = (16, 22, 16), (250, 251, 247), (240, 128, 122), (96, 26, 32)


class Fig(rabbit.Fig):
    base, light, shade, rim, cast = GREEN, (112, 200, 84), (34, 112, 32), (26, 92, 28), (30, 90, 30)
    dense, depth = 16, 20
    pile, glint = 0.32, (0.26, 0.24)

    def __init__(self, turn=None, fluff=0.13):
        super().__init__(turn, fluff)

    # ---- 身体 ----

    def leg(self, pts, toe=0.0, root=1.5):
        """腿和脚。toe 是脚尖的方向（0 右，90 下）。"""
        pts = curve(pts)
        x, y = pts[-1]
        q = math.radians(toe)
        shoe = ellipse(x + math.cos(q) * 10, y + math.sin(q) * 10, 27, 15.5, toe)
        self.blob([shoe], [(pts, np.linspace(21, 16, len(pts)))], fade=(*pts[0], 21 * root) if root else None, shadow=0.2)

    def arm(self, pts, root=1.5):
        pts = curve(pts)
        self.blob([ellipse(*pts[-1], 18, 18)], [(pts, np.linspace(18, 15.5, len(pts)))], fade=(*pts[0], 17 * root) if root else None, shadow=0.2)

    def torso(self, hip, neck, fat=0.0):
        mid = ((hip[0] + neck[0]) / 2, (hip[1] + neck[1]) / 2)
        self.blob(strokes=[([hip, mid, neck], [42 + fat, 39 + fat * 0.9, 30])], smooth=5)

    # ---- 头 ----

    def head(self, x, y, view="front", tilt=0.0, eyes="open", mouth="grin", blush=0.0, look=(0, 0), k=1.0, layer=None):
        """layer="face" 时不画眼珠，眼珠另存一层，由程序平移来看光标。"""
        at = lambda pts: move(pts, x, y, tilt, k)
        face, spots, wide = {
            "q": (24, [(-20, 1.0), (62, 0.92)], 106), "side": (48, [(12, 0.96), (76, 0.74)], 98),
        }.get(view, (0, [(-43, 1.0), (43, 1.0)], 111))
        back = "back" in view
        if view == "backq":
            spots = [(-30, 1.0), (54, 0.94)]
        # 头是饱满的横椭圆，两颊略鼓
        self.blob([at(ellipse(0, -5, wide - 5, 71)), at(ellipse(-20, 3, wide - 20, 63)), at(ellipse(20, 3, wide - 20, 63))], smooth=8, shadow=0.5)
        whole = self.last
        for i in ((1, 0) if view != "front" else (0, 1)):
            bx, narrow = spots[i]
            turn = 0 if view == "side" else (-6, 6)[i]
            foot = at([(bx * 0.96, -16)])[0]
            self.blob([at(ellipse(bx, -57, 30 * narrow, 41, turn))], fade=(*foot, 38 * k), shadow=0.12)
            whole = whole | self.last
        self.last = whole
        if back:
            return
        if blush:
            for cx in (face - 74, face + 74):
                self.glow(at(ellipse(cx, 6, 15, 10)), (176, 220, 96), blush * 0.8, 6)
        kinds = (eyes, eyes) if isinstance(eyes, str) else eyes
        for i, ((bx, narrow), kind) in enumerate(zip(spots, kinds)):
            self._eye(at, bx, -55, kind, (-1, 1)[i], look, layer, narrow)
        for s in (-1, 1):
            self.paint(INK, [at(ellipse(face + s * 10, -31, 4.8, 5))], clip=whole)
            self.paint((130, 140, 130), [at(ellipse(face + s * 10 - 1.4, -32.8, 1.4, 1.4))], clip=whole)
        self.last = whole
        self._mouth(at, mouth, face)

    def _eye(self, at, ex, ey, kind, side, look, layer, narrow):
        E = lambda dx, dy, rx, ry, rot=0: at(ellipse(ex + dx * narrow, ey + dy, rx * narrow, ry, rot))
        L = lambda pts: at(np.array(pts, float) * (narrow, 1) + (ex, ey))
        arc = lambda up, w: L([(w * t, up * (1 - t * t) - up / 2) for t in np.linspace(-1, 1, 17)])
        if kind in ("blink", "sleep"):
            return self.pen(arc(11, 18), 3.4, INK)
        if kind == "happy":
            return self.pen(arc(-18, 18), 3.8, INK)
        if kind == "squint":
            return self.pen(L([(side * 16, -13), (-side * 13, 0), (side * 16, 13)]), 3.8, INK)
        ball = E(side * 1.5, 1, 20, 28.5, -side * 7)
        self.paint((28, 92, 28), [E(side * 1.5, 1, 21.4, 30, -side * 7)])
        self.paint((206, 214, 206), [ball])
        inside = self.mask([ball])
        self.paint(WHITE, [E(side * 1.5 - 0.8, 0, 19, 27, -side * 7)], clip=inside)
        if kind == "dizzy":
            t = np.linspace(0, 4.4 * math.pi, 80)
            r = 1 + t * 1.15
            return self.pen(L(np.stack([np.cos(t) * r, np.sin(t) * r], 1)), 2.6, INK)
        if kind == "white":
            return self.paint(INK, [E(0, 0, 5, 7)])
        if kind in ("spark", "teary"):
            self.paint(INK, [E(side * 1.5, 2, 16, 22.5)])
            if kind == "spark":
                star = [(0, -11), (3, -3), (10, 0), (3, 3), (0, 11), (-3, 3), (-10, 0), (-3, -3)]
                self.paint(WHITE, [L(np.array(star) + (-3, -5)), E(6, 13, 3.4, 3.6)])
            else:
                self.paint(WHITE, [E(-5, -7, 6, 7), E(6, 5, 3.4, 3.6)])
                self.paint(rabbit.TEAR, [E(0, 20, 15, 8)], clip=inside)
            return
        # 眼皮：遮到哪里、往外的斜度
        lid = {"half": (-3, 0), "grumpy": (-8, -8), "sad": (-12, 8), "smug": (-5, 3)}.get(kind)
        if layer != "face":
            k = 1.15 if kind == "wide" else 1.0
            self.pupil(E, look[0] * 0.8, look[1] * 0.9, 10.2 * k, 15 * k, inside)
        if lid:
            h, slope = lid
            edge = [(-40, h + slope * -side * 1.4), (40, h + slope * side * 1.4)]
            self.paint((66, 154, 50), [L([(-40, -50), (40, -50), edge[1], edge[0]])], clip=self.mask([E(side * 1.5, 1, 21.4, 30, -side * 7)]))
            self.pen(L(edge), 2.8, INK, clip=self.mask([E(side * 1.5, 1, 23, 31, -side * 7)]))

    def pupil(self, E, lx, ly, rx, ry, clip=None):
        self.paint(INK, [E(lx, ly, rx, ry)], clip=clip)

    def _mouth(self, at, kind, c):
        head = self.last
        line = lambda pts, r=2.8: self.pen(at(curve([(c + x, y - 4) for x, y in pts])), r, INK, clip=head)
        shapes = {
            "smile": [(-32, 0), (-18, 13), (0, 18), (18, 13), (32, 0)],
            "flat": [(-22, 8), (0, 10), (22, 8)],
            "chew": [(-13, 8), (-6, 12), (0, 9), (6, 12), (13, 8)],
            "frown": [(-22, 18), (-11, 9), (0, 6), (11, 9), (22, 18)],
            "wavy": [(-28, 10), (-17, 4), (-6, 12), (6, 5), (17, 12), (28, 6)],
        }
        if kind in shapes:
            line(shapes[kind])
            if kind == "smile":
                self._creases(line, 31)
            return
        if kind == "blep":
            line(shapes["smile"])
            return self.tongue(at, [(c + 11, 17), (c + 13, 27)], 9)
        if kind == "o":
            shape = at(ellipse(c, 8, 10, 13))
        else:
            w, h = {"grin": (27, 23), "laugh": (31, 36), "open": (28, 44), "pant": (29, 35)}[kind]
            low = [(c + w * math.cos(t), h * math.sin(t) ** 0.85 - 4) for t in np.linspace(0, math.pi, 30)]
            shape = at(np.vstack([low, curve([(c - w, -4), (c - w * 0.5, 3), (c, 5), (c + w * 0.5, 3), (c + w, -4)])]))
        self.paint(INK, [shape], [(np.vstack([shape, shape[:1]]), 2.1)], clip=head)
        self.paint(MOUTH, [shape])
        inside = self.mask([shape])
        if kind == "o":
            return
        self.paint(TONGUE, [at(ellipse(c, h * 0.86, w * (0.95 if kind == "grin" else 0.78), h * (0.68 if kind == "grin" else 0.52)))], clip=inside)
        self._creases(line, w)
        if kind == "pant":
            self.tongue(at, [(c + 4, 26), (c + 7, 42), (c + 6, 52)], 12)

    @staticmethod
    def _creases(line, w):
        """嘴角的小褶子：往外弯的细弧。"""
        for s in (-1, 1):
            line([(s * (w - 1), -11), (s * (w + 1), -2), (s * (w + 4), 5), (s * (w + 9), 10)], 1.7)

    def tongue(self, at, pts, r):
        p = at(curve(pts))
        self.pen(p, r, INK)
        self.pen(p, r - 2.8, TONGUE)


# ---------------- 摆姿势 ----------------

def joint(start, a, b, upper=33, lower=33, k=1.0):
    """两节的胳膊或腿：a 是第一节、b 是第二节的角度，0 朝下，正数往右抬；k 是伸长几倍。"""
    upper, lower = upper * k, lower * k
    (x, y), a, b = start, math.radians(a), math.radians(b)
    mid = (x + math.sin(a) * upper, y + math.cos(a) * upper)
    return [(x, y), mid, (mid[0] + math.sin(b) * lower, mid[1] + math.cos(b) * lower)]


def front(eyes="open", mouth="grin", tilt=0.0, hx=0, hy=0, arms="down", legs=((-3, -3), (3, 3)), y=0, view="front", layer=None, fat=0.0, over=False, **kw):
    """正面站着。arms 是 "down"、"hips"、None，或左右各一组角度；legs 是左右腿的角度；y 是整个人抬高多少。"""
    f = Fig()
    back = "back" in view
    for s, (a, b) in zip((-1, 1), legs):
        pts = joint((s * 19, -84 - y), a, b, 34, 35)
        f.leg(pts, 90 - s * 90, root=0)
    f.torso((0, -92 - y), (0, -146 - y + hy * 0.5), fat)
    pair = {"down": ((-22, -10), (22, 10)), "hips": ((-58, 50), (58, -50))}.get(arms, arms)
    draw = lambda: [f.arm(joint((s * 29, -143 - y + hy * 0.5), *p[:2], 30, 31, *p[2:])) for s, p in zip((-1, 1), pair)]
    if pair and not over:
        draw()
    f.head(hx, -235 - y + hy, "back" if back else "front", tilt, eyes, mouth, layer=layer, **kw)
    if pair and over:
        draw()
    return f


def turn(eyes="open", mouth="grin", tilt=0.0, view="q", lean=0.0, hip=(0, -84), legs=((4, 2), (-4, -6)), arms=((20, 34), (-8, 6)), head=(0, 0),
         toes=(0, 0), ground=True, up=0.0, layer=None, fat=0.0, over=False, **kw):
    """朝右的侧前方。legs、arms 都是（远处那条，近处那条）的角度，胳膊给 None 就不画；ground 让较低的脚正好踩在地上，up 再离地多高。"""
    f = Fig()
    legs = [joint((hip[0] + dx, hip[1]), a, b, 34, 35) for dx, (a, b) in zip((10, -10), legs)]
    if ground:
        d = -15 - up - max(p[-1][1] for p in legs)
        hip = (hip[0], hip[1] + d)
        legs = [[(x, y + d) for x, y in p] for p in legs]
    q = math.radians(lean)
    along = lambda n, side=0: (hip[0] + math.sin(q) * n + math.cos(q) * side, hip[1] - math.cos(q) * n + math.sin(q) * side)
    far, near = [joint(along(58, side), *p[:2], 30, 31, *p[2:]) if p else None for side, p in zip((20, -12), arms)]
    f.leg(legs[0], toes[0], root=0)
    if far and not over:
        f.arm(far, root=0)
    f.torso(along(6), along(62), fat)
    f.leg(legs[1], toes[1], root=1.6)
    if near and not over:
        f.arm(near)
    x, y = along(150)
    f.head(x + head[0], y + head[1], view, tilt, eyes, mouth, layer=layer, **kw)
    if over:
        [f.arm(p) for p in (far, near) if p]
    return f


def seated(eyes="open", mouth="grin", tilt=0.0, lean=-8.0, arms=((26, 40), (-40, -16)), legs=((82, 90), (76, 88)), head=(0, 0), **kw):
    """坐在地上，两腿往前伸。"""
    return turn(eyes, mouth, tilt, lean=lean, hip=(-34, -38), legs=legs, arms=arms, toes=(-70, -70), ground=False, head=head, **kw)


def lying(eyes, mouth, kick=0.0, up=True, **kw):
    """躺在地上，头在右边。up 为真时仰面，手脚朝上。"""
    f = Fig()
    if up:
        f.leg([(-62, -42), (-96, -66 - kick), (-104, -98 - kick)], -80, root=0)
        f.arm([(20, -56), (12, -90), (22 + kick, -116)], root=0)
        f.torso((-52, -40), (10, -42))
        f.leg([(-60, -34), (-104, -46 + kick), (-122, -76 + kick)], -80)
        f.head(78, -76, "front", 74, eyes, mouth, k=0.94, **kw)
        f.arm([(-2, -50), (-22, -82), (-12 - kick, -108)])
    else:           # 脸朝下趴平
        f.leg([(-60, -26), (-98, -22), (-128, -16)], 175, root=0)
        f.arm([(30, -30), (76, -20), (130, -17)], root=0)
        f.torso((-50, -32), (14, -34), -6)
        f.leg([(-60, -24), (-94, -18), (-116, -15)], 175)
        f.head(66, -72, "q", 6, eyes, mouth, k=0.94, **kw)
        f.arm([(4, -30), (16, -18), (30, -17)])
    return f


def walk(n, count, stride, lean, bounce, bend, **kw):
    """走路、跑步的一格：两条腿差半圈，胳膊和腿反着摆。"""
    limbs = []
    for half in (0.5, 0):
        p = (n / count + half) * 2 * math.pi
        a = math.sin(p) * stride
        fold = max(0.0, math.cos(p)) * bend + 6     # 往前迈的那条腿屈膝
        limbs.append((a, a - fold))
    swing = [-a * 0.95 for a, _ in limbs]
    arms = [(a, a + 24 + bend * 0.7) for a in swing]
    up = abs(math.sin(n / count * 2 * math.pi)) * bounce
    toes = [max(-25, min(60, -(b) * 0.7)) for _, b in limbs]
    return turn(lean=lean, legs=limbs, arms=arms, toes=toes, up=up, **kw)


def jog(n, view):
    """迎面（或背对）跑过来的 8 帧：左右轮流抬腿。"""
    s = math.sin(n / 8 * 2 * math.pi)
    lift = (max(0, s), max(0, -s))
    f = Fig()
    y = 5 * abs(s)
    order = (0, 1)
    for i in order:
        side = (-1, 1)[i]
        x = side * 19
        f.leg([(x, -84 - y), (x + side * 5 * lift[i], -52 - y - 12 * lift[i]), (x + side * 2, -15 - 34 * lift[i])], 90 if lift[i] > 0.3 else 90 - side * 90, root=0)
    f.torso((0, -92 - y), (0, -146 - y))
    for i in order:
        side = (-1, 1)[i]
        g = lift[1 - i]
        f.arm([(side * 29, -143 - y), (side * 50, -118 - y), (side * (48 - 20 * g), -98 - y - 26 * g)])
    f.head(-3 * s, -235 - y, view, -3 * s, "open", "laugh" if n % 4 in (1, 2, 3) else "grin")
    return f


def ball(i):
    """抱成一团，按 45 度一张转着滚。"""
    f = Fig((0, -112, 45 * i))
    f.blob([ellipse(0, -112, 100, 98)], smooth=4)
    f.head(14, -132, "q", 20, "squint", "wavy", k=0.82)
    f.leg([(-60, -50), (-10, -40), (36, -44)], 0)
    f.arm([(-66, -92), (-30, -66), (18, -70)])
    return f


DOWN = (14, 8)
flip = lambda p: (-p[0], -p[1], *p[2:])


def build(name):
    n = int(name[-1]) if name[-1].isdigit() and "34" not in name else 0
    clip = re.sub(r"_\d$", "", name)
    if clip == "run_side":
        return walk(n, 7, 46, 13, 12, 62, mouth="laugh" if n in (1, 2, 4, 5) else "grin")
    if clip in ("run_down", "run_up"):
        return jog(n, "back" if clip == "run_up" else "front")
    if clip == "jump":
        if n in (0, 3):     # 屈膝：起跳前、落地
            return turn(("open", "happy")[n // 3], ("grin", "laugh")[n // 3], (-2, 4)[n // 3], lean=(26, 16)[n // 3], legs=((66, -44), (58, -50)), arms=(((-30, -50), (-52, -70)), ((70, 100), (30, 80)))[n // 3])
        if n == 1:
            return turn("open", "laugh", -6, lean=6, legs=((6, -14), (-16, -34)), toes=(30, 50), arms=((112, 160, 2.1), (-112, -164, 2.0)))
        return turn("happy", "laugh", 0, lean=4, legs=((56, -20), (26, -66)), toes=(0, 40), arms=((104, 140, 1.8), (-108, -146, 1.8)))
    if clip == "held":
        s = (-20, 0, 20, 0)[n]
        if n == 3:
            f = front("squint", "wavy", legs=((-44, -70), (44, 10)), arms=(flip((110, 150)), (110, 60)), y=4)
        else:
            f = front(("open", "squint", "open")[n], "o", s * 0.2, legs=((s * 0.7 - 6, s), (s * 0.7 + 6, s)), arms=((s * 0.6 - 24, s * 0.9 - 16), (s * 0.6 + 24, s * 0.9 + 16)))
        return f
    if clip == "scoot":     # 坐在地上往前蹭
        return seated(("half", "half", "happy", "happy")[n], ("flat", "wavy", "smile", "laugh")[n], (0, 4, -3, -5)[n], lean=(-6, 2, -2, -12)[n],
                      legs=(((82, 90), (76, 88)), ((104, 58), (100, 54)), ((90, 84), (86, 80)), ((82, 92), (76, 90)))[n], arms=((40, 60), ((-46, -20), (-30, -8), (-56, -30), (-50, -22))[n]))
    if clip == "ball":
        return ball(n)
    if clip == "belly":
        return lying("happy", "laugh", (0, 10)[n], blush=0.6)
    if clip == "pat_down":
        s = -1 if n < 2 else 1
        hit = n % 2
        pair = [flip(DOWN), DOWN]
        pair[(s + 1) // 2] = ((s * 8, -s * 14) if hit else (s * 112, s * 158, 1.5))
        return front("open", "grin", s * (5 if hit else 0), hy=10 if hit else 0, arms=tuple(pair), look=(s * 3, 10), legs=((-12, 6), (12, -6)) if hit else ((-3, -3), (3, 3)), y=-4 if hit else 0)
    if clip == "pat_up":
        s = -1 if n < 2 else 1
        pair = [flip(DOWN), DOWN]
        pair[(s + 1) // 2] = (s * 112, s * (140, 168)[n % 2], (1.8, 2.3)[n % 2])
        return front("open", "laugh", -s * 6, hx=-s * 8, arms=tuple(pair), look=(s * 6, -9), over=True)
    if clip == "pat_side":
        return turn("open", "laugh" if n % 2 else "grin", (0, 5, -4, 0)[n], lean=(0, 8, 0, 10)[n], arms=((40, 70), ((104, 140, 1.9), (62, 66, 1.9), (112, 152, 2.1), (96, 100, 2.5))[n]), over=True, look=((4, 0), (5, 8), (5, -6), (7, 0))[n])
    if clip == "pet":       # 被摸头，害羞地挠挠头
        return turn("happy", "laugh", (-6, -11)[n], arms=((30, 50), ((-118, -168, 2.0), (-116, -176, 2.0))[n]), over=True, blush=0.7)
    if clip == "lick":      # 0、1 舔嘴，2、3 拿手抹脸
        if n < 2:
            return turn(("open", "happy")[n], "blep", (0, -4)[n], blush=0.3, arms=((30, 60), (20, 80)))
        return turn(("half", "blink")[n - 2], "flat", (3, 7)[n - 2], arms=((40, 60), ((70, 172, 1.5), (90, 186, 1.8))[n - 2]), over=True)
    if clip == "groom":     # 0、1 拍拍肚子上的灰，2、3 挠头
        if n < 2:
            return front(("open", "half")[n], "smile", (-4, 4)[n], look=((-4, 9), (4, 9))[n], arms=(((-60, 40), (30, 10)), ((-30, -10), (60, -40)))[n], hy=5)
        return front(("half", "squint")[n - 2], "smile", (7, 10)[n - 2], arms=(flip(DOWN), ((116, 166, 2.1), (112, 176, 2.1))[n - 2]), over=True)
    if clip == "hot":
        if n == 2:
            f = lying("sad", "pant", up=False)
            f.drop(6, -168), f.drop(-12, -136, 0.8)
            return f
        if n == 3:
            return turn("happy", "laugh", -5, arms=((60, 160), (-30, 40)))
        f = turn(("sad", "half")[n], "pant", (4, 1)[n], lean=8, arms=((26, 34), ((60, 150), (70, 128))[n]), over=True)
        f.drop(-62, -300 + n * 12), f.drop(-78, -270 + n * 10, 0.8)
        return f
    if clip == "full":
        if n < 2:           # 吃撑了
            return front(("half", "happy")[n], ("wavy", "laugh")[n], (-4, 5)[n], arms=((-50, 34), (50, -34)), fat=(20, 24)[n], legs=((-10, -4), (10, 4)), blush=0.5)
        if n == 2:          # 没电，垂头丧气
            return turn("half", "frown", 10, lean=12, head=(6, 12), arms=((10, 4), (4, 0)), legs=((8, -8), (0, -14)))
        return front("open", "laugh", 0, arms=(flip((98, 184, 1.6)), (98, 184, 1.6)), legs=((-12, -6), (12, 6)), over=True)
    if clip == "tilt":      # 双手捧脸
        return front("spark", "laugh", (-9, 9)[n], hx=(-3, 3)[n], arms=((-74, -176, 1.45), (74, 176, 1.45)), over=True, blush=0.8)
    if clip == "shy":       # 捂眼睛，再偷看
        return front(("squint", ("spark", "squint"))[n], "wavy", 0, hy=6, arms=(((-150, -188, 2.35), (150, 188, 2.35)), ((-126, -190, 1.6), (150, 188, 2.35)))[n], over=True, blush=1.0)
    if clip == "puff":      # 吓一跳，毛都竖起来
        f = Fig(fluff=2.2)
        for s in (-1, 1):
            f.leg(joint((s * 19, -86), s * (34 - n * 14), s * 10, 34, 35), 90 - s * 90, root=0)
        f.torso((0, -92), (0, -146), 4)
        for s in (-1, 1):
            f.arm(joint((s * 29, -143), s * 104, s * (150 - n * 20), 30, 31, 1.7))
        f.head(0, -235, "front", 0, "white", ("open", "wavy")[n])
        return f
    if clip == "teary":
        f = front("teary", ("frown", "wavy")[n], 0, hy=6, arms=((-34, 70), (34, -70)), blush=0.4)
        if n:
            for s in (-1, 1):
                f.drop(s * 62, -240, 1.2), f.drop(s * 70, -212, 0.95)
        return f
    if clip == "jitome":    # 抱着胳膊
        return front("half", "flat", (-3, 3)[n], look=((-9, 4), (9, 4))[n], arms=((-30, 74), (30, -74)))
    if clip == "tsun":      # 抱胳膊扭头
        if n == 0:
            return turn("blink", "frown", -9, "side", arms=((30, 96), (10, 88)), blush=0.6)
        return turn("half", "frown", -3, arms=((30, 96), (10, 88)), blush=0.6, look=(8, 3))
    if clip == "glance":
        if n == 0:
            return turn(view="backq", tilt=3, legs=((16, 4), (-14, -22)), arms=((-10, 4), (16, 26)))
        return turn("smug", "smile", 5, arms=((20, 34), (-46, 30)), look=(6, 2), blush=0.4)
    if clip == "hug":       # 张开双臂求抱
        return front(("spark", "happy")[n], "laugh", (-5, 5)[n], arms=(flip((92, (112, 128)[n], 1.6)), (92, (112, 128)[n], 1.6)), over=True, blush=0.8, legs=((-8, -2), (8, 2)))
    if clip == "pounce":
        if n < 2:           # 起跑的架势
            return turn("wide", ("flat", "smile")[n], 0, lean=(34, 30)[n], legs=((72, -20), (20, -56)), arms=((40, 50), ((-60, -20), (-70, -30))[n]), toes=(0, 30), look=(6, 4))
        if n == 2:          # 飞身扑出去
            return turn("wide", "laugh", 8, lean=58, hip=(-46, -112), ground=False, legs=((-62, -80), (-74, -92)), toes=(120, 110), arms=((112, 100), (104, 94)), head=(-6, -14))
        return turn("open", "laugh", 6, lean=40, legs=((80, -30), (50, -70)), toes=(0, 40), arms=((44, 30), (34, 20)), look=(5, 10))
    if clip == "arch":      # 伸懒腰
        if n == 0:
            return turn("half", "flat", 4, arms=((60, 130), (40, 110)))
        if n == 1:
            return front("squint", "wavy", 0, arms=(flip((112, 166, 2.4)), (112, 166, 2.4)), over=True, y=2)
        if n == 2:
            return front("happy", "open", 9, hx=8, arms=(flip((108, 150, 2.2)), (74, 180, 1.5)), over=True)
        return front("happy", "smile", -3, arms="hips")
    if clip == "dash":      # 急刹，再一屁股滑出去
        if n < 2:
            return turn("wide", ("o", "wavy")[n], (-8, -10)[n], lean=(-20, -25)[n], legs=((50, 38), (34, 22)), toes=(-22, -22), arms=((110, 130), (-80, -100)))
        return seated(("wide", "happy")[n - 2], ("o", "laugh")[n - 2], (-9, -6)[n - 2], lean=-20, legs=((96, 100), (82, 90)), arms=((120, 140), (-62, -40)))
    if clip == "trip":      # 绊倒，脸着地
        if n == 0:
            return turn("wide", "o", 10, lean=32, legs=((-20, -80), (12, -10)), toes=(70, 0), arms=((110, 120), (90, 70)))
        if n == 1:
            return turn("white", "open", 24, lean=66, hip=(-50, -100), ground=False, legs=((-80, -110), (-96, -130)), toes=(150, 160), arms=((120, 130), (90, 80)), head=(-10, 0))
        return lying(("squint", "dizzy")[n - 2], ("wavy", "flat")[n - 2], up=False)
    if clip == "squat":     # 使劲
        return turn(("squint", "grumpy")[n], ("wavy", "frown")[n], (0, 5)[n], lean=(16, 20)[n], legs=((80, -34), (72, -40)), arms=((60, 130), (44, 120)), blush=0.9)
    return {
        "sit_front": lambda: front(),
        "face_blink": lambda: front("blink"),
        "sit_34": lambda: turn(),
        "sit_34_blink": lambda: turn("blink"),
        "sit_side": lambda: turn(view="side"),
        "sit_side_blink": lambda: turn("blink", view="side"),
        "rest_loaf": lambda: seated(),
        "rest_loaf_blink": lambda: seated("blink"),
        "rest_drowsy": lambda: seated("half", "flat", 8, lean=0, head=(4, 8), arms=((40, 60), (30, 50))),
        "rest_sleep": lambda: lying("sleep", "smile", up=False),
        "face_happy": lambda: front("happy", "laugh", arms=(flip((80, 160, 1.4)), (80, 160, 1.4)), blush=0.5),
        "face_surprised": lambda: front("white", "o", arms=((-80, -140, 1.4), (80, 140, 1.4))),
        "face_curious": lambda: front("wide", "flat", 8, hx=4, arms=(flip(DOWN), (52, 196)), over=True),
        "face_sleepy": lambda: front("half", "flat", 0, hy=10),
        "face_yawn": lambda: front("happy", "open", -4, arms=(flip(DOWN), (128, 178)), over=True),
        "face_dizzy": lambda: front("dizzy", "wavy", -8, hx=-4, arms=((-50, -30), (50, 80))),
        "face_grumpy": lambda: front("grumpy", "frown", 0, hy=6, arms="hips"),
        "look_back": lambda: turn("sad", "flat", -4, look=(-9, 2), arms=((20, 30), (-34, -60))),
        "innocent": lambda: turn("smug", "o", -5, look=(6, -4), blush=0.4, arms=((-10, -30), (-34, -60))),
        "back": lambda: front(view="back"),
        "back_34": lambda: turn(view="backq", arms=((-8, 2), (14, 22))),
    }[name]()


# 眼睛会动的几张：眼白画在脸上，瞳孔单独一层
EYED = {
    "sit_front": lambda layer: front(layer=layer),
    "sit_34": lambda layer: turn(layer=layer),
    "sit_side": lambda layer: turn(view="side", layer=layer),
    "rest_loaf": lambda layer: seated(layer=layer),
    "face_curious": lambda layer: front("wide", "flat", 8, hx=4, arms=(flip(DOWN), (52, 196)), over=True, layer=layer),
}


class Pupils(Fig):
    """同一个姿势只留下眼珠。"""

    drawing = False

    def blob(self, *a, **kw):
        self.last = np.zeros(self.px.shape[:2], bool)

    def paint(self, *a, **kw):
        if self.drawing:
            super().paint(*a, **kw)

    def pupil(self, *a):
        self.drawing = True
        super().pupil(*a)
        self.drawing = False


def render(name):
    global Fig
    if name.endswith("_eyes"):
        whole, Fig = Fig, Pupils
        try:
            f = EYED[name[:-5]](None)
        finally:
            Fig = whole
    elif name in EYED:
        f = EYED[name]("face")
    else:
        f = build(name)
    return name, *rabbit.save(f.finish(), OUT / f"{name}.png")


def tray():
    """托盘图标只画头。"""
    f = Fig()
    f.head(0, -150)
    im = Image.fromarray(f.finish())
    box = im.getbbox()
    side = max(box[2] - box[0], box[3] - box[1]) + 8
    left, top = (box[0] + box[2] - side) // 2, (box[1] + box[3] - side) // 2
    im.crop((left, top, left + side, top + side)).resize((256, 256), Image.LANCZOS).save(CRATE / "assets/tray_plush.png", optimize=True)


def main():
    # 名字和顺序直接取自猫的帧表，保证两边一一对应
    order = re.findall(r"assets/frames/(\w+)\.png", (CRATE / "src/frames.rs").read_text(encoding="utf-8"))
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.png"):
        old.unlink()
    with cf.ProcessPoolExecutor() as pool:
        done = list(pool.map(render, order))
    tray()
    rows = [f'        (include_bytes!("../assets/plush/{n}.png"), {x}, {y}),' for n, x, y, _ in done]
    (CRATE / "src/plush_frames.rs").write_bytes((
        "//! 由 s2-assets/tools/plush.py 生成，不要手改。\n\n"
        "/// 测试蛙的每一帧，格式和顺序同 `frames::frames`。\n"
        "#[rustfmt::skip]\n"
        "#[inline(never)]\n"
        "pub fn frames() -> &'static [(&'static [u8], i32, i32)] {\n"
        "    &[\n" + "\n".join(rows) + "\n    ]\n}\n").encode())
    print(len(done), "帧，共", sum(d[3] for d in done) // 1024, "KB")


if __name__ == "__main__":
    main()

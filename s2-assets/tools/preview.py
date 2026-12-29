"""拼动作总览图和两段预览动画，存到 s2-assets/preview。"""
import math
import pathlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "preview"
OUT.mkdir(exist_ok=True)
FEET, FULL = (320, 420), 300          # 帧画布里的脚底位置；猫坐高 300 像素
DARK, LIGHT, BLUE = (32, 33, 38), (246, 247, 249), (112, 138, 172)
FONT = "C:/Windows/Fonts/msyh.ttc"
font = lambda n: ImageFont.truetype(FONT, n)
CACHE = {}
RUN = {"run_side": 7, "run_down": 8, "run_up": 8}   # 每个方向一圈几帧


def sprite(name, size, flip=False, contour=True, sy=1.0):
    """缩到坐高 size 像素；轮廓外加一圈很细的半透明深色边，浅色桌面上才看得清。"""
    key = (name, size, flip, contour, sy)
    if key in CACHE:
        return CACHE[key]
    im = Image.open(ROOT / "frames" / f"{name}.png").convert("RGBa")
    k = size / FULL
    w, h = round(im.width * k), round(im.height * k)
    ax, ay = FEET[0] * k, FEET[1] * k
    im = im.resize((w, h), Image.LANCZOS)
    if sy != 1.0:  # 以脚底为准伸缩
        im = im.transform((w, h), Image.AFFINE, (1, 0, 0, 0, 1 / sy, ay - ay / sy), Image.BICUBIC)
    if flip:
        im, ax = im.transpose(Image.FLIP_LEFT_RIGHT), im.width - ax
    im = im.convert("RGBA")
    if contour:
        a = im.getchannel("A").point(lambda v: 255 if v > 150 else int(v * 0.6))
        a = a.filter(ImageFilter.MaxFilter(3)).filter(ImageFilter.GaussianBlur(0.6))
        under = Image.new("RGBA", im.size, (26, 16, 34, 0))
        under.putalpha(a.point(lambda v: int(v * 0.42)))
        under.alpha_composite(im)
        im = under
    CACHE[key] = (im, ax, ay)
    return CACHE[key]


def put(dst, name, x, y, size, flip=False, contour=True, lift=0.0, sy=1.0):
    """把猫的脚底放到 (x, y)，先画影子。"""
    h = min(lift / (size * 0.35), 1)
    rx, ry, pad = size * 0.44 * (1 - 0.3 * h), size * 0.10 * (1 - 0.3 * h), int(size * 0.4)
    w, hh = int(rx * 2 + pad * 2), int(ry * 2 + pad * 2)
    sh = Image.new("L", (w, hh), 0)
    ImageDraw.Draw(sh).ellipse((pad, pad, w - pad, hh - pad), fill=int(255 * 0.27 * (1 - 0.7 * h)))
    sh = sh.filter(ImageFilter.GaussianBlur(size * 0.035 * (1 + 2 * h)))
    shadow = Image.new("RGBA", (w, hh), (0, 0, 0, 0))
    shadow.putalpha(sh)
    dst.alpha_composite(shadow, (max(int(x - w / 2), 0), max(int(y - hh / 2 - size * 0.02), 0)))
    im, ax, ay = sprite(name, size, flip, contour, sy)
    ox, oy = round(x - ax), round(y - ay - lift)
    crop = (max(-ox, 0), max(-oy, 0), min(im.width, dst.width - ox), min(im.height, dst.height - oy))
    if crop[2] > crop[0] and crop[3] > crop[1]:
        dst.alpha_composite(im.crop(crop), (max(ox, 0), max(oy, 0)))


def overview():
    rows = [("坐姿和眨眼", ["sit_front", "sit_34", "sit_side", "face_blink", "sit_34_blink", "sit_side_blink"]),
            ("侧跑 7 帧", [f"run_side_{i}" for i in range(7)]),
            ("朝下跑 8 帧", [f"run_down_{i}" for i in range(8)]),
            ("朝上跑 8 帧", [f"run_up_{i}" for i in range(8)]),
            ("跳 4 帧 / 被拎起 4 帧", [f"jump_{i}" for i in range(4)] + [f"held_{i}" for i in range(4)]),
            ("表情：开心 惊讶 好奇 困 打哈欠 晕 生气", ["face_" + n for n in
             ("happy", "surprised", "curious", "sleepy", "yawn", "dizzy", "grumpy")]),
            ("趴下 / 犯困 / 睡着", ["rest_loaf", "rest_loaf_blink", "rest_drowsy", "rest_sleep"])]
    size, cw, ch = 104, 152, 158
    for bg, ink, out in ((DARK, (170, 176, 190), "总览图-深色底.png"), (LIGHT, (90, 96, 110), "总览图-浅色底.png")):
        im = Image.new("RGBA", (cw * 8, ch * len(rows)), bg + (255,))
        d = ImageDraw.Draw(im)
        for r, (label, names) in enumerate(rows):
            for i, n in enumerate(names):
                put(im, n, cw * (i + 0.5) + 4, ch * r + 142, size, lift=22 if n.startswith("held") else 0)
            d.text((10, ch * r + 5), label, font=font(14), fill=ink)
        im.convert("RGB").save(OUT / out, optimize=True)


def save_gif(frames, name, ms):
    frames = [f.convert("RGB") for f in frames]
    pal = Image.new("RGB", (frames[0].width, frames[0].height * 3))
    for i, f in enumerate((frames[0], frames[len(frames) // 3], frames[2 * len(frames) // 3])):
        pal.paste(f, (0, i * f.height))
    pal = pal.quantize(255, method=Image.Quantize.MEDIANCUT)
    q = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in frames]
    q[0].save(OUT / name, save_all=True, append_images=q[1:], duration=ms, loop=0, optimize=False)
    print(name, len(frames), "帧", (OUT / name).stat().st_size // 1024, "KB")


def cycles():
    """旧 4 帧和新 7～8 帧按同样的步频对比。"""
    size, cw, h, frames = 150, 290, 236, []
    old = {"run_side": "run_side_neon", "run_down": "run_down_neon", "run_up": "run_up_neon"}
    scale = {"run_side": 0.423, "run_down": 0.407, "run_up": 0.418}
    for i in range(56):                                   # 7 帧和 8 帧的公倍数，首尾相接
        im = Image.new("RGBA", (cw * 3, h * 2), DARK + (255,))
        d = ImageDraw.Draw(im)
        for c, n in enumerate(old):
            key = f"old_{n}_{i // 2 % 4}"
            path = ROOT / "frames" / f"{key}.png"
            if not path.exists():
                raw = Image.open(ROOT / "raw" / f"{old[n]}.png").convert("RGBa")
                cell = raw.crop((1024 * (i // 2 % 4), 0, 1024 * (i // 2 % 4 + 1), 1024))
                k = scale[n]
                cell = cell.resize((round(1024 * k), round(1024 * k)), Image.LANCZOS)
                page = Image.new("RGBa", (640, 480))
                page.paste(cell, (round(320 - 480 * k), round(420 - 910 * k)))
                page.convert("RGBA").save(path)
            put(im, key, cw * (c + 0.5) + 8, 206, size)
            put(im, f"{n}_{i % RUN[n]}", cw * (c + 0.5) + 8, h + 206, size)
        d.text((12, 8), "原来 4 帧", font=font(16), fill=(170, 176, 190))
        d.text((12, h + 8), "现在 7～8 帧", font=font(16), fill=(170, 176, 190))
        frames.append(im)
    save_gif(frames, "跑步对比.gif", 40)
    for f in (ROOT / "frames").glob("old_*.png"):
        f.unlink()


class Cat:
    """跟随参数和 exe 相同，长度按 Z 倍放大。"""

    def __init__(self, x, y, z):
        self.x, self.y, self.z = x, y, z
        self.smooth, self.speed, self.chasing, self.hold = None, 0.0, False, 0.0
        self.face, self.mode, self.dist, self.frame, self.wait = True, "side", 0.0, 0, 0.0

    def follow(self, c, dt):
        z = self.z
        s = self.smooth or c
        k = 1 - math.exp(-dt / 0.15)
        s = self.smooth = (s[0] + (c[0] - s[0]) * k, s[1] + (c[1] - s[1]) * k)
        dx, dy = (s[0] - self.x) / z, (s[1] - self.y) / z
        gap = math.hypot(max(abs(dx) - 40, 0), max(abs(dy) - 40, 0))
        if not self.chasing:
            self.hold = self.hold + dt if gap > 80 else 0
            self.chasing = self.hold >= 0.1
        if self.chasing:
            rem = gap - 40
            if rem <= 0.5:
                self.chasing, self.speed, self.hold = False, 0.0, 0.0
            else:
                self.speed = min(self.speed + 3600 * dt, min(900, max(80, rem * 4)))
                mv, n = min(self.speed * dt, rem), math.hypot(dx, dy)
                self.x, self.y = self.x + dx / n * mv * z, self.y + dy / n * mv * z
                self.dist, self.wait = self.dist + mv, self.wait + dt
                angle = math.degrees(math.atan2(abs(dy), abs(dx)))
                self.mode = ("down" if dy > 0 else "up") if angle > (60 if self.mode == "side" else 40) else "side"
                if self.dist >= 12 and self.wait >= 1 / 30:  # 每 12 DIP 换一帧，最高 30 帧/秒
                    self.frame, self.dist, self.wait = self.frame + 1, 0.0, 0.0
        if abs(dx) > 24:
            self.face = dx > 0

    def look(self, c):
        dx, dy = c[0] - self.x, c[1] - self.y
        a = abs(dx) / max(math.hypot(dx, dy), 1)
        return "sit_front" if a < 0.45 else "sit_34" if a < 0.93 else "sit_side"


def story():
    """把所有动作和表情串成一段。50 帧/秒，1.5 倍大小。"""
    W, H, Z, S, DT = 960, 540, 1.5, 120, 1 / 50
    # 光标路线：(秒, x, y)
    path = [(0, 700, 250), (0.5, 700, 250), (1.0, 170, 300), (2.9, 170, 300), (3.4, 230, 70), (4.9, 230, 70),
            (5.5, 790, 150), (7.4, 790, 150), (7.8, 770, 480), (9.6, 770, 480),   # 三个方向跑
            (10.2, None, None), (11.6, None, None),                               # 点一下：跳
            (12.0, None, None), (12.8, 560, 170), (13.4, 380, 170), (14.0, 560, 170), (14.5, 470, 250),  # 拎起来晃
            (16.6, 600, 330), (24.2, 600, 330), (24.7, 130, 200), (28.0, 130, 200)]
    bg = Image.new("RGBA", (W, H), LIGHT + (255,))
    d = ImageDraw.Draw(bg)
    d.rectangle((0, 0, W // 2, H), fill=DARK + (255,))
    for x0, col in ((0, (52, 55, 63)), (W // 2, (226, 229, 234))):
        for i in range(8):
            d.rounded_rectangle((x0 + 40, 44 + i * 56, x0 + 40 + (330 if i % 3 else 220), 54 + i * 56), 5, fill=col)
    cat, out, t, label, spot = Cat(560, 300, Z), [], 0.0, "", None
    while t < 27.4:
        for (t0, x0, y0), (t1, x1, y1) in zip(path, path[1:]):
            if t0 <= t < t1:
                here = (cat.x, cat.y - 6)
                if spot is None and (x0 is None or x1 is None) and x0 is not None:
                    spot = (x0, y0)
                a = (x0, y0) if x0 is not None else here
                b = (x1, y1) if x1 is not None else here
                if t0 == 12.0:
                    a = spot2 = here if t - DT < 12.0 else spot2
                k = (t - t0) / (t1 - t0)
                k = k * k * (3 - 2 * k)
                c = (a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k)
        name, lift, sy, flip_ok = None, 0.0, 1.0, True
        breath = 1 + 0.012 * math.sin(t * 2.4)
        feet = 0.0
        if t < 10.2 or t >= 25.0:
            cat.follow(c, DT)
            if cat.chasing:
                name, label = f"run_{cat.mode}_{cat.frame % RUN['run_' + cat.mode]}", "追光标"
            else:
                name, sy, label = cat.look(c), breath, "看着光标"
                if 2.35 < t < 2.9 or 26.6 < t:
                    name, label = "face_happy", "追上了，开心"
                elif 6.6 < t < 7.6:
                    name, label = "face_curious", "好奇"
                elif 9.0 < t < 9.15 or 4.6 < t < 4.72:
                    name = "face_blink" if name == "sit_front" else name + "_blink"
        elif t < 12.0:
            u = t - 10.4                                             # 点一下，跳
            name, sy, label = cat.look(c), breath, "点一下"
            if 0 <= u < 0.12:
                name, label = "jump_0", "跳"
            elif 0.12 <= u < 0.72:
                v = (u - 0.12) / 0.6
                name, lift, label = ("jump_1" if v < 0.35 else "jump_2"), 4 * v * (1 - v) * 0.42 * S, "跳"
            elif 0.72 <= u < 0.9:
                name, label = "jump_3", "落地"
            elif 0.9 <= u:
                name, label = "face_happy", "开心"
        elif t < 14.5:
            u = t - 12.0                                             # 拎起来晃
            cat.x, cat.y = c[0], c[1] + 6
            v = math.sin((t - 12.0) * math.tau / 1.2)
            name = "held_0" if v > 0.5 else "held_2" if v < -0.5 else ("held_1" if int(t * 5) % 2 else "held_3")
            feet, lift, label = min(u / 0.25, 1) * 0.14 * S, 0.0, "拎起来晃"
        else:
            u = t - 14.5
            label, sy = "", breath
            if u < 0.16:
                name, sy, label = "jump_3", 1.0, "放下"
            elif u < 1.5:
                name, label = "face_dizzy", "晃晕了"
            elif u < 2.5:
                name, label = "face_grumpy", "生气"
            elif u < 3.6:
                name, label = "sit_34", "没人理"
                if 3.0 < u < 3.12:
                    name = "sit_34_blink"
            elif u < 4.5:
                name, label = "face_sleepy", "困了"
            elif u < 5.5:
                name, label = "face_yawn", "打哈欠"
            elif u < 6.3:
                name, label = "rest_loaf", "趴下"
            elif u < 7.0:
                name, label = "rest_drowsy", "犯困"
            elif u < 10.0:
                name, sy, label = "rest_sleep", 1 + 0.03 * math.sin(t * 2.0), "睡着"
            else:
                name, sy, label = "face_surprised", 1.0, "惊醒"
            cat.smooth, cat.face = (cat.x, cat.y), True
        front = name.startswith("face") or name.startswith("held") or name in ("sit_front",) or "_down" in name or "_up" in name
        im = bg.copy()
        put(im, name, cat.x, cat.y + S / 2, S, flip=not front and not cat.face, lift=lift + feet, sy=round(sy, 3))
        cd = ImageDraw.Draw(im)
        px, py = c
        cd.polygon([(px, py), (px, py + 17), (px + 4, py + 13), (px + 7, py + 20), (px + 10, py + 19),
                    (px + 7, py + 12), (px + 12, py + 12)], fill="white", outline="black")
        cd.text((16, H - 34), label, font=font(18), fill=(200, 205, 216))
        out.append(im)
        t += DT
    save_gif(out, "全动作预览.gif", 20)


overview()
cycles()
story()

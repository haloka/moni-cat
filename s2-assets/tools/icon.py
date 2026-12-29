"""从正脸坐姿做托盘图标：只留头，眼睛和描边加粗，缩到 16 像素也认得出。

用法: python icon.py <输出.png> [对比图.png]
"""
import pathlib
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = pathlib.Path(__file__).resolve().parent.parent
SIDE = 256


def head(eye_scale, line, drop_whiskers=True):
    """头部方图。eye_scale 放大眼睛，line 是描边加粗的像素。"""
    face = Image.open(ROOT / "frames/sit_front_face.png").convert("RGBA")
    eyes = Image.open(ROOT / "frames/sit_front_eyes.png").convert("RGBA")
    a = np.asarray(face).astype(np.float32) / 255
    ys, xs = np.where(a[..., 3] > 0.9)
    top = ys.min()
    chin = top + 196                                # 头的下缘，下面是身子
    left, right = xs[(ys < top + 60)].min(), xs[(ys < top + 60)].max()
    cx = (left + right) / 2
    # 用椭圆截出头，把身子和胡须去掉
    mask = Image.new("L", face.size, 0)
    d = ImageDraw.Draw(mask)
    d.rectangle((left - 12, top - 12, right + 12, top + 95), fill=255)
    d.ellipse((left - 6, top + 10, right + 6, chin), fill=255)
    solid = Image.fromarray(((a[..., 3] > 0.9) * 255).astype(np.uint8))
    keep = Image.fromarray(np.minimum(np.asarray(mask), np.asarray(solid)))
    if drop_whiskers:
        keep = keep.filter(ImageFilter.MinFilter(9)).filter(ImageFilter.MaxFilter(9))
    box = (int(cx - 120), int(top - 22), int(cx + 120), int(top - 22 + 240))
    keep = keep.crop(box).resize((SIDE, SIDE), Image.LANCZOS)
    body = face.crop(box).resize((SIDE, SIDE), Image.LANCZOS)
    # 描边：沿头的轮廓，颜色按位置渐变（红→黄→青→蓝，和猫身一致）
    grow = keep.filter(ImageFilter.MaxFilter(3))
    for _ in range(line):
        grow = grow.filter(ImageFilter.MaxFilter(3))
    yy, xx = np.mgrid[0:SIDE, 0:SIDE] / SIDE
    stops = [(0.0, (255, 92, 84)), (0.35, (255, 176, 74)), (0.6, (250, 226, 92)), (1.0, (92, 226, 240))]
    t = (xx * 0.55 + yy * 0.6).clip(0, 1)
    rgb = np.dstack([np.interp(t, [s[0] for s in stops], [s[1][c] for s in stops]) for c in range(3)])
    low = ((yy - 0.55) / 0.3).clip(0, 1)[..., None]
    rgb = rgb * (1 - low) + np.array([84, 206, 250]) * low
    out = Image.fromarray(np.dstack([rgb, np.asarray(grow)]).astype(np.uint8), "RGBA")
    fill = Image.new("RGBA", (SIDE, SIDE), (18, 10, 12, 0))
    fill.putalpha(keep)
    out.alpha_composite(fill)
    inner = np.asarray(body).copy()                 # 内耳直接用原画
    warm = (inner[..., 0] > 200) & (inner[..., 1] > 110) & (inner[..., 1] < 215) & (inner[..., 2] < 190) & (yy < 0.5)
    ear = Image.fromarray((warm * 255).astype(np.uint8)).filter(ImageFilter.MinFilter(9)).filter(ImageFilter.MaxFilter(9))
    peach = Image.new("RGBA", (SIDE, SIDE), (255, 176, 130, 0))
    peach.putalpha(Image.fromarray(np.minimum(np.asarray(ear), np.asarray(keep))))
    out.alpha_composite(peach)
    # 眼睛各自放大
    e = eyes.crop(box).resize((SIDE, SIDE), Image.LANCZOS)
    for half in (0, 1):
        part = e.crop((half * SIDE // 2, 0, (half + 1) * SIDE // 2, SIDE))
        b = part.getchannel("A").point(lambda v: 255 if v > 100 else 0).getbbox()
        eye = part.crop(b)
        w, h = round(eye.width * eye_scale), round(eye.height * eye_scale * 0.92)
        eye = eye.resize((w, h), Image.LANCZOS)
        ex, ey = half * SIDE // 2 + (b[0] + b[2]) // 2, (b[1] + b[3]) // 2
        out.alpha_composite(eye, (ex - w // 2, ey - h // 2))
    return out


def shrink(im, n):
    return im.convert("RGBa").resize((n, n), Image.BOX).convert("RGBA")


VARIANTS = {"直接缩小": None, "眼睛 1.5 线 4": (1.5, 4), "眼睛 2 线 6": (2.0, 6), "眼睛 2.4 线 9": (2.4, 9), "采用": (2.2, 8)}
if len(sys.argv) > 2:
    from PIL import ImageFont
    sheet = Image.new("RGB", (1180, 130 * len(VARIANTS) + 10), (90, 90, 90))
    d = ImageDraw.Draw(sheet)
    for r, (name, v) in enumerate(VARIANTS.items()):
        if v:
            im = head(*v)
        else:
            f = Image.open(ROOT / "frames/sit_front.png").convert("RGBA")
            im = f.crop((190, 100, 450, 360)).resize((SIDE, SIDE), Image.LANCZOS)
        y = 10 + r * 130
        d.text((8, y + 50), name, font=ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 15), fill="white")
        x = 130
        for bg in ((28, 28, 30), (238, 238, 240)):
            for n in (16, 20, 24, 32):
                t = Image.new("RGBA", (n, n), bg + (255,))
                t.alpha_composite(shrink(im, n))
                sheet.paste(t.convert("RGB").resize((120, 120), Image.NEAREST), (x, y))
                x += 126
            x += 16
    sheet.save(sys.argv[2])
head(2.2, 8).save(sys.argv[1], optimize=True)

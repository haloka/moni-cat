"""把 raw/ 里的动作表切成统一比例的帧，存到 s2-assets/frames。

统一约定：猫坐着 300 像素高（对应默认 80 DIP），画布 640x480，脚底中点在 (320, 420)。
"""
import pathlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter
from scipy import ndimage

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "frames"
OUT.mkdir(exist_ok=True)
CANVAS, FEET, HELD_TOP = (640, 480), (320, 420), 96

# 名字: (文件, 列数, 用哪几列, 缩放, 水平对齐, 垂直对齐)
#   水平: head=头对齐  paws=脚对齐  body=整组共用中心
#   垂直: floor=整组共用地面（腾空帧会离地）  feet=各自落地  top=头顶对齐（被拎起）
SHEETS = {
    "sit_front": ("sit2_neon", 2, (0,), 0.257, "paws", "feet"),
    "sit_34": ("sit34_neon", 1, (0,), 0.198, "body", "feet"),
    "sit_side": ("sit2_neon", 2, (1,), 0.256, "body", "feet"),
    "run_side": ("run_side8", 8, range(1, 8), 0.625, "head", "floor"),   # 第 1 张和第 8 张重复，去掉一张
    "run_down": ("run_down8", 8, range(8), 0.566, "head", "floor"),
    "run_up": ("run_up8", 8, range(8), 0.592, "head", "floor"),
    "jump": ("jump", 4, range(4), 0.423, "head", "feet"),
    "held": ("held", 4, range(4), 0.407, "head", "top"),
    "rest": ("rest", 4, range(3), 0.423, "body", "floor"),      # 第 4 张背上多了紫毛，不用
    "scoot": ("scoot", 4, range(4), 0.423, "body", "floor"),
    "squat": ("squat", 4, (0, 1), 0.423, "body", "floor"),
    "after": ("squat", 4, (2, 3), 0.423, "body", "tail"),        # 尾巴垂得比脚低，按脚对齐
    "pat_side": ("pat_side", 4, range(4), 0.423, "paws", "feet"),
    "pat_down": ("pat_down", 4, range(4), 0.385, "head", "sit"),        # 拍地那只爪比脚低，按坐着的脚对齐
    "pat_up": ("pat_up", 4, range(4), 0.395, "feet", "feet"),
    "turn": ("turn", 2, (0, 1), 0.257, "head", "feet"),
    "pet": ("pet", 4, (0, 1), 0.423, "paws", "feet"),
    "belly": ("pet", 4, (2, 3), 0.423, "body", "floor"),
    "pounce": ("pounce", 4, range(4), 0.423, "body", "feet"),
    "arch": ("arch", 4, range(4), 0.423, "body", "feet"),
    "dash": ("dash", 4, range(4), 0.423, "body", "floor"),
    "trip": ("trip", 4, range(4), 0.423, "body", "feet"),
    "lick": ("lick", 4, range(4), 0.423, "body", "feet"),
    "groom": ("groom", 4, range(4), 0.423, "body", "feet"),
    "hot": ("hot", 4, range(4), 0.423, "body", "feet"),
    "full": ("full", 4, range(4), 0.423, "body", "feet"),
    "tilt": ("anime_a", 4, (0, 1), 0.377, "paws", "feet"),
    "shy": ("anime_a", 4, (2, 3), 0.377, "paws", "feet"),
    "puff": ("anime_b", 4, (0, 1), 0.44, "body", "feet"),
    "teary": ("anime_b", 4, (2, 3), 0.385, "head", "feet"),
    "jitome": ("anime_c", 4, (0, 1), 0.377, "paws", "feet"),
    "tsun": ("anime_c", 4, (2, 3), 0.385, "head", "feet"),
    "glance": ("anime_d", 4, (0, 1), 0.41, "body", "feet"),
    "hug": ("anime_d", 4, (2, 3), 0.39, "body", "feet"),
    "face_a": ("face_a", 4, range(4), 0.377, "paws", "feet"),
    "face_b": ("face_b", 4, range(4), 0.377, "paws", "feet"),
}
RENAME = {
    "face_a_0": "face_blink", "face_a_1": "face_happy", "face_a_2": "face_surprised", "face_a_3": "face_curious",
    "face_b_0": "face_sleepy", "face_b_1": "face_yawn", "face_b_2": "face_dizzy", "face_b_3": "face_grumpy",
    "rest_0": "rest_loaf", "rest_1": "rest_drowsy", "rest_2": "rest_sleep",
    "after_0": "look_back", "after_1": "innocent",
    "turn_0": "back", "turn_1": "back_34",
}


def premul(im):
    a = np.asarray(im.convert("RGBA")).astype(np.float32) / 255
    a[..., :3] *= a[..., 3:]
    return a


def save(arr, path):
    a = arr[..., 3:]
    rgb = np.where(a > 0, arr[..., :3] / np.maximum(a, 1e-4), 0)
    Image.fromarray((np.dstack([rgb, a]).clip(0, 1) * 255 + 0.5).astype(np.uint8), "RGBA").save(path, optimize=True)


def place(cell, k, anchor, at):
    """按 k 缩放，把 cell 里的 anchor 点放到画布的 at 位置。"""
    w, h = round(cell.shape[1] * k), round(cell.shape[0] * k)
    s = np.dstack([np.asarray(Image.fromarray(cell[..., i]).resize((w, h), Image.LANCZOS)) for i in range(4)]).clip(0, 1)
    out = np.zeros((CANVAS[1], CANVAS[0], 4), np.float32)
    x, y = round(at[0] - anchor[0] * k), round(at[1] - anchor[1] * k)
    x0, y0, x1, y1 = max(x, 0), max(y, 0), min(x + w, CANVAS[0]), min(y + h, CANVAS[1])
    out[y0:y1, x0:x1] = s[y0 - y:y1 - y, x0 - x:x1 - x]
    return out, s[..., 3].sum() - out[..., 3].sum()


def span(mask, y0, y1):
    xs = np.where(mask[int(y0):int(y1) + 1].any(0))[0]
    return xs[0], xs[-1]


def close_eyes(arr):
    """把睁着的眼睛换成一条向下弯的弧线，用来眨眼。"""
    rgb, a = arr[..., :3], arr[..., 3]
    hot = (rgb.max(2) > 0.55) & (rgb.max(2) - rgb.min(2) > 0.35) & (a > 0.95)
    lab, n = ndimage.label(hot)
    im = Image.fromarray((np.dstack([rgb, a]) * 255).astype(np.uint8), "RGBA")
    found = 0
    for i, sl in enumerate(ndimage.find_objects(lab), 1):
        h, w = sl[0].stop - sl[0].start, sl[1].stop - sl[1].start
        fill = (lab[sl] == i).mean()
        if not (18 <= h <= 48 and 8 <= w <= 26 and h > w and fill > 0.65):
            continue
        found += 1
        cy, cx = (sl[0].start + sl[0].stop) / 2, (sl[1].start + sl[1].stop) / 2
        ring = arr[int(cy), max(sl[1].start - 8, 0), :3] * 255
        ImageDraw.Draw(im).ellipse((cx - w / 2 - 4, cy - h / 2 - 4, cx + w / 2 + 4, cy + h / 2 + 4),
                                   fill=tuple(int(v) for v in ring) + (255,))
        big = Image.new("RGBA", (320, 240), (0, 0, 0, 0))
        r = max(w * 1.0, 13) * 4
        ImageDraw.Draw(big).arc((160 - r, 120 - r * 0.9, 160 + r, 120 + r * 0.6), 20, 160, fill=(255, 186, 74, 255), width=14)
        small = big.resize((80, 60), Image.LANCZOS)
        glow = small.filter(ImageFilter.GaussianBlur(2.5))
        for layer in (glow, small):
            im.alpha_composite(layer, (int(cx - 40), int(cy - 30)))
    out = np.asarray(im).astype(np.float32) / 255
    return out, found


def split_eyes(arr, big):
    """拆成没有眼睛的脸和只有眼睛的一层（都是预乘），程序平移眼睛来看光标。"""
    rgb, a = arr[..., :3], arr[..., 3]
    hot = (rgb.max(2) > 0.35) & (rgb.max(2) - rgb.min(2) > 0.25) & (a > 0.95)
    lab, _ = ndimage.label(hot)
    face, eyes, found = arr.copy(), np.zeros_like(arr), []
    for i, sl in enumerate(ndimage.find_objects(lab), 1):
        h, w = sl[0].stop - sl[0].start, sl[1].stop - sl[1].start
        if not (18 <= h <= (70 if big else 48) and 8 <= w <= (44 if big else 28) and h > w * 1.1 and (lab[sl] == i).mean() > 0.6):
            continue
        spot = ndimage.binary_fill_holes(lab == i)
        soft = ndimage.gaussian_filter(ndimage.binary_dilation(spot, iterations=2).astype(np.float32), 1.0)
        wipe = ndimage.gaussian_filter(ndimage.binary_dilation(spot, iterations=5).astype(np.float32), 1.5)[..., None].clip(0, 1)
        ring = ndimage.binary_dilation(spot, iterations=11) & ~ndimage.binary_dilation(spot, iterations=6) & (rgb.max(2) < 0.2)
        fill = np.append(rgb[ring].mean(0), 1.0)
        face = face * (1 - wipe) + fill * wipe
        eyes = eyes * (1 - soft[..., None]) + np.dstack([rgb, np.ones_like(a)]) * soft[..., None]
        found.append((w, h))
    return face.clip(0, 1), eyes.clip(0, 1), found


for old in OUT.glob("*.png"):
    old.unlink()
for name, (file, cols, use, k, hor, ver) in SHEETS.items():
    sheet = premul(Image.open(ROOT / "raw" / f"{file}.png"))
    sheet[sheet[..., 3] < 16 / 255] = 0  # 官方建议：低于 16 当作空
    cw = sheet.shape[1] // cols
    cells = [sheet[:, i * cw:(i + 1) * cw] for i in use]
    if name == "tsun":  # 扭头那张画反了方向，翻成和偷瞄那张一致
        cells[0] = cells[0][:, ::-1]
    masks = [c[..., 3] > 0.8 for c in cells]
    tops = [np.where(m.any(1))[0][0] for m in masks]
    bots = [np.where(m.any(1))[0][-1] for m in masks]
    xs = []
    for m, t, b in zip(masks, tops, bots):
        band = {"head": (t, t + (b - t) * 0.25), "paws": (b - (b - t) * 0.08, b), "feet": (b - (b - t) * 0.10, b),
                "body": (t, b)}[hor]
        xs.append(sum(span(m, *band)) / 2)
    if hor == "body":
        xs = [float(np.mean(xs))] * len(xs)
    if hor == "head":  # 头对齐后，整组再平移，让整只猫的平均中心落在画布中线
        shift = np.mean([sum(span(m, t, b)) / 2 - x for m, t, b, x in zip(masks, tops, bots, xs)])
        xs = [x + shift for x in xs]
    lost = 0.0
    for i, (c, x, t, b) in enumerate(zip(cells, xs, tops, bots)):
        y, at_y = {"floor": (max(bots), FEET[1]), "feet": (b, FEET[1]), "top": (t, HELD_TOP), "tail": (b, FEET[1] + 15),
                    "sit": (min(bots) if i % 2 else b, FEET[1])}[ver]
        arr, miss = place(c, k, (x, y), (FEET[0], at_y))
        lost = max(lost, miss)
        key = f"{name}_{i}" if len(cells) > 1 else name
        save(arr, OUT / f"{RENAME.get(key, key)}.png")
        if key in ("sit_front", "sit_34", "sit_side", "rest_0", "face_a_3"):
            face, eyes, found = split_eyes(arr, key == "face_a_3")
            save(face, OUT / f"{RENAME.get(key, key)}_face.png")
            save(eyes, OUT / f"{RENAME.get(key, key)}_eyes.png")
            print(f"  {key} 拆眼睛: {found}")
        if key in ("sit_34", "sit_side", "rest_0"):
            shut, n = close_eyes(np.dstack([np.where(arr[..., 3:] > 0, arr[..., :3] / np.maximum(arr[..., 3:], 1e-4), 0).clip(0, 1), arr[..., 3]]))
            Image.fromarray((shut * 255 + 0.5).astype(np.uint8), "RGBA").save(OUT / f"{RENAME.get(key, key)}_blink.png", optimize=True)
            print(f"  {key} 眨眼: 找到 {n} 只眼睛")
    edge = max(max(c[:, 0, 3].max(), c[:, -1, 3].max()) for c in cells)
    print(f"{name}: 高 {[int((b - t) * k) for t, b in zip(tops, bots)]} 离地 {[int((max(bots) - b) * k) for b in bots]} "
          f"切口 {edge:.2f} 画布外 {lost:.0f}")
# 团成的球按 8 个角度各存一张；直径 230，底边贴地
ball = Image.open(ROOT / "raw/ball.png").convert("RGBA")
solid = np.asarray(ball)[..., 3] > 204
ys, xs = np.where(solid.any(1))[0], np.where(solid.any(0))[0]
# 用不含耳朵的圆弧定圆心：上、右、下三边都是圆的
r = (ys[-1] - ys[0]) / 2
cx, cy = xs[-1] - r, (ys[0] + ys[-1]) / 2
half = int(r * 1.35)
page = Image.new("RGBA", (half * 2, half * 2), (0, 0, 0, 0))
page.paste(ball, (round(half - cx), round(half - cy)))
k = 115 / r
for i in range(8):
    turned = page.convert("RGBa").rotate(-45 * i, Image.BICUBIC).convert("RGBA")   # 顺时针，往右滚
    arr, _ = place(premul(turned), k, (half, half + r), FEET)
    save(arr, OUT / f"ball_{i}.png")

# 爪尖位置（相对脚底中点，素材像素），填到 brain.rs 的 paw_tip
for name, pick in (("pat_side_1", "right"), ("pat_side_3", "right"), ("pat_down_1", "down"), ("pat_down_3", "down"),
                   ("pat_up_1", "left"), ("pat_up_3", "right"), ("pounce_3", "right")):
    m = np.asarray(Image.open(OUT / f"{name}.png"))[..., 3] > 200
    yy, xx = np.where(m)
    if pick in ("left", "right") and name.startswith("pat_up"):
        keep = yy < yy.min() + 110
        yy, xx = yy[keep], xx[keep]
    if name.startswith("pounce"):
        keep = yy > yy.max() - 25
        yy, xx = yy[keep], xx[keep]
    i = {"right": xx.argmax(), "left": xx.argmin(), "down": yy.argmax()}[pick]
    near = (abs(xx - xx[i]) < 14) & (abs(yy - yy[i]) < 26)
    print(f"  爪尖 {name}: ({int(np.median(xx[near])) - FEET[0]}, {int(np.median(yy[near])) - FEET[1]})")
print("共", len(list(OUT.glob("*.png"))), "帧，", sum(f.stat().st_size for f in OUT.glob("*.png")) // 1024, "KB")

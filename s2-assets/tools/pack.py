"""把 s2-assets/frames 的帧裁掉空边、降噪后放进 moni-core，并生成 frames.rs。"""
import pathlib

import numpy as np
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRATE = ROOT.parent / "crates/moni-core"
OUT = CRATE / "assets/frames"
FEET = (320, 420)
ORDER = (["sit_front", "face_blink", "sit_34", "sit_34_blink", "sit_side", "sit_side_blink"]
         + [f"run_side_{i}" for i in range(7)] + [f"run_down_{i}" for i in range(8)] + [f"run_up_{i}" for i in range(8)]
         + [f"jump_{i}" for i in range(4)] + [f"held_{i}" for i in range(4)]
         + ["rest_loaf", "rest_loaf_blink", "rest_drowsy", "rest_sleep"]
         + ["face_" + n for n in ("happy", "surprised", "curious", "sleepy", "yawn", "dizzy", "grumpy")]
         + ["squat_0", "squat_1"] + [f"scoot_{i}" for i in range(4)] + ["look_back", "innocent"]
         + [f"{n}_{i}" for n in ("pat_side", "pat_down", "pat_up") for i in range(4)] + ["back", "back_34"]
         + [f"pet_{i}" for i in range(2)] + [f"belly_{i}" for i in range(2)]
         + [f"{n}_{i}" for n in ("pounce", "arch", "dash", "trip") for i in range(4)] + [f"ball_{i}" for i in range(8)]
         + [f"{n}_{i}" for n in ("lick", "groom", "hot", "full") for i in range(4)]
         + [f"{n}_{i}" for n in ("tilt", "shy", "puff", "teary", "jitome", "tsun", "glance", "hug") for i in range(2)])
# 眼睛会动的几张：脸和眼睛分开存，眼睛那层排在最后，顺序与 brain.rs 的 eyes_index 一致
EYED = ["sit_front", "sit_34", "sit_side", "rest_loaf", "face_curious"]
have = {f.stem for f in (ROOT / "frames").glob("*.png")}
want = set(ORDER) | {f"{n}_{k}" for n in EYED for k in ("face", "eyes")}
assert want == have, want ^ have
SOURCE = {n: f"{n}_face" for n in EYED}
ORDER += [f"{n}_eyes" for n in EYED]

for f in OUT.glob("*.png"):
    f.unlink()
rows, total = [], 0
for name in ORDER:
    a = np.asarray(Image.open(ROOT / "frames" / f"{SOURCE.get(name, name)}.png").convert("RGBA")).copy()
    a[a[..., 3] < 10] = 0
    keep = a[..., 3] > 0
    # 每个颜色分量留 6 位，肉眼看不出，文件小很多
    q = np.minimum((a.astype(int) + 2) // 4 * 4, 255).astype(np.uint8)
    q[a[..., 3] >= 250, 3] = 255
    q[~keep] = 0
    ys, xs = np.where(keep.any(1))[0], np.where(keep.any(0))[0]
    box = (int(xs[0]), int(ys[0]), int(xs[-1]) + 1, int(ys[-1]) + 1)
    path = OUT / f"{name}.png"
    Image.fromarray(q, "RGBA").crop(box).save(path, optimize=True)
    total += path.stat().st_size
    rows.append(f'    (include_bytes!("../assets/frames/{name}.png"), {box[0] - FEET[0]}, {box[1] - FEET[1]}),')
(CRATE / "src/frames.rs").write_text(
    "//! 由 s2-assets/tools/pack.py 生成，不要手改。\n\n"
    "/// 每帧：PNG 数据，左上角相对脚底中点的位置（素材像素，猫坐高 300）。\n"
    "///\n"
    "/// 写成不内联的函数，图片只进目标码；写成常量的话，编译中间产物里会多存一份（8 MB）。\n"
    "#[inline(never)]\n"
    "pub fn frames() -> &'static [(&'static [u8], i32, i32)] {\n"
    "    &[\n" + "\n".join(rows) + "\n    ]\n}\n",
    encoding="utf-8", newline="\n")
print(len(ORDER), "帧，共", total // 1024, "KB")

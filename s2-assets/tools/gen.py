"""S2 素材生成：按 jobs 里的名字调用 gemini-nano-banana-3，结果存到 s2-assets/raw。

用法: uv run --with google-genai --with pillow python gen.py <参考图> <名字>...
参考图也可以用已生成的图（名字写 raw/xxx.png 由 jobs 指定）。
"""
import base64
import concurrent.futures as cf
import json
import pathlib
import sys
import time

from google import genai

ROOT = pathlib.Path(__file__).resolve().parent.parent
RAW = ROOT / "raw"
JOBS = json.loads((ROOT / "tools" / "jobs.json").read_text(encoding="utf-8"))
client = genai.Client(http_options={"api_version": "v1beta", "timeout": 300_000})


def run(name, ref):
    job = JOBS[name]
    prompt = "\n".join(JOBS["_common"][k] for k in job["common"]) + "\n" + job["prompt"]
    inputs = []
    for p in [ref] + [str(RAW / r) for r in job.get("refs", [])]:
        data = pathlib.Path(p).read_bytes()
        mime = "image/png" if data[:4] == b"\x89PNG" else "image/jpeg"
        inputs.append({"type": "image", "mime_type": mime, "data": base64.b64encode(data).decode()})
    inputs.append({"type": "text", "text": prompt})
    fmt = {"type": "image", "mime_type": "image/png", "aspect_ratio": job["aspect"], "image_size": "2K"}
    if job.get("background"):
        fmt["background"] = job["background"]
    t = time.time()
    r = client.interactions.create(
        model="gemini-nano-banana-3",
        input=inputs,
        response_format=fmt,
        generation_config={"thinking_level": "high"},
    )
    if not r.output_image or not r.output_image.data:
        return f"{name}: 没有图片 {r.output_text!r}"
    out = RAW / f"{name}.png"
    out.write_bytes(base64.b64decode(r.output_image.data))
    return f"{name}: {out.stat().st_size // 1024} KB, {time.time() - t:.0f} 秒"


ref, names = sys.argv[1], sys.argv[2:]
with cf.ThreadPoolExecutor(9) as ex:
    for f in cf.as_completed([ex.submit(run, n, ref) for n in names]):
        try:
            print(f.result(), flush=True)
        except Exception as e:  # noqa: BLE001 - 单张失败不影响其他
            print("失败:", type(e).__name__, str(e)[:300], flush=True)

"""sheet.py <wayland|x11> <before.mp4> <t0 ms> <after.mp4> <t0 ms> <out.png> <title>   one frame every 100 ms from t0"""
import subprocess, sys
from PIL import Image, ImageDraw, ImageFont
mode, b, tb, a, ta, out, title = sys.argv[1:]
W, H = (420, 104) if mode == "wayland" else (400, 90)
h = 104 if mode == "wayland" else 124
def frames(v):
    raw = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", v, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
    n = W * h * 3
    return [Image.frombytes("RGB", (W, h), raw[i * n:(i + 1) * n]).crop((0, 0, W, H)) for i in range(len(raw) // n)]
font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 14)
times = list(range(-100, 1201, 100))
s = Image.new("RGB", (90 + 2 * W + 10, 44 + len(times) * (H + 4)), "white"); d = ImageDraw.Draw(s)
d.text((6, 4), title, fill="black", font=font)
for k, (v, t0, lab) in enumerate(((b, tb, "before (main f2e7994)"), (a, ta, "after (d93bde3)"))):
    x = 90 + k * (W + 10); d.text((x, 23), lab, fill="black", font=font); fr = frames(v)
    for r, t in enumerate(times):
        s.paste(fr[min(len(fr) - 1, round((int(t0) + t) * 30 / 1000))], (x, 44 + r * (H + 4)))
for r, t in enumerate(times): d.text((6, 44 + r * (H + 4) + H // 2 - 8), f"{t:+d} ms", fill="black", font=font)
s.save(out)

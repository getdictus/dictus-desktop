"""smart_gap.py <run.mp4> <run.times> <sheet.png> <title>   pill and cancel circle over time, from the paste (0 ms).
video_ms is the wall-clock time of the first frame (x11grab). A part counts as up when its dark fill hides the wallpaper: the pill at its left end,
the circle beside its icon (both patches are clear of the bars and of the icon)."""
import subprocess, sys
from PIL import Image, ImageDraw, ImageFont
v, times, sheet, title = sys.argv[1:]
W, H, PILL, CIRC = 420, 104, (12, 44, 27, 60), (317, 30, 326, 38)
ts = [float(x.split(",")[0]) for x in subprocess.run(["ffprobe", "-loglevel", "error", "-select_streams", "v", "-show_entries", "frame=pts_time", "-of", "csv=p=0", v], capture_output=True, text=True).stdout.split()]
raw = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", v, "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
n = W * H * 3; fr = [Image.frombytes("RGB", (W, H), raw[i * n:(i + 1) * n]) for i in range(len(raw) // n)]
assert len(fr) == len(ts), (len(fr), len(ts))
ev = {k: float(x) for k, x in (l.strip().split("=") for l in open(times))}; t0 = ev["paste_ms"]
v0 = ev.pop("video_ms"); t = [(x - ts[0]) * 1000 + v0 - t0 for x in ts]
lum = lambda im, b: sum(im.convert("L").crop(b).getdata()) / ((b[2] - b[0]) * (b[3] - b[1]))
P, C = [lum(f, PILL) for f in fr], [lum(f, CIRC) for f in fr]
i0 = min(range(len(t)), key=lambda i: abs(t[i]))       # processing: both up
bg = lambda s: max(s); full = lambda s: s[i0]
op = lambda s: [max(0, min(1, (bg(s) - x) / (bg(s) - full(s)))) for x in s]
p, c = op(P), op(C)
print(title); print("events, ms from the paste:", {k[:-3]: round(x - t0) for k, x in ev.items()})
def changes(name, s):
    out, up = [], s[i0] > .5
    for i in range(i0, len(s)):
        if up and s[i] < .05: out.append(f"gone at {t[i]:+.0f}"); up = False
        elif not up and s[i] > .95: out.append(f"back at {t[i]:+.0f}"); up = True
    print(f"  {name}: up at 0" + "".join(", " + o for o in out) + f"; at the end of the video ({t[-1]:+.0f}): {'up' if s[-1] > .5 else 'not shown'}")
changes("pill", p); changes("circle", c); print(f"  largest opacity difference pill/circle: {max(abs(a - b) for a, b in zip(p[i0:], c[i0:])):.2f}")
font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 14)
want = [x for x in (-100, 100, 300, 400, 500, 600, 700, 800, 900, 1000, 1200, 1600, 2000, 2400) if x < t[-1]]
s = Image.new("RGB", (90 + W, 26 + len(want) * (H + 4)), "white"); d = ImageDraw.Draw(s); d.text((6, 4), title, fill="black", font=font)
for r, w in enumerate(want):
    i = min(range(len(t)), key=lambda i: abs(t[i] - w)); y = 26 + r * (H + 4)
    s.paste(fr[i], (90, y)); d.text((6, y + H // 2 - 8), f"{t[i]:+.0f} ms", fill="black", font=font)
s.save(sheet)

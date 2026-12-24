"""circle.py <video|png>...  size of the cancel circle in the 420x104 nested GNOME crop (overlay window top at y=10).
For a video, only the transcribing frames count: tall bars at the left end of the pill, pill fully opaque."""
import subprocess, sys
W, H = 420, 104
for v in sys.argv[1:]:
    raw = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", v, "-f", "rawvideo", "-pix_fmt", "gray", "-"], capture_output=True).stdout
    out = []
    for f in range(len(raw) // (W * H)):
        px = lambda x, y: raw[(f * H + y) * W + x]
        if v.endswith(".mp4"):
            sweep = sum(px(x, y) > 45 for x in range(100, 200) for y in (43, 61)) > 60 # bars at least 18 px tall over the centre
            if not (sweep and px(20, 52) < 22): continue
        dark = lambda x, y: px(x, y) < 40
        xs = [x for x in range(302, 400) if dark(x, 70)]            # chord 18 px below the centre, clear of the icon
        ys = [y for y in range(10, H) if dark(335, y) or dark(365, y)]
        half = (max(xs) - min(xs) + 1) / 2
        out.append((round(2 * (half ** 2 + 18.5 ** 2) ** .5), sum(dark(x, 10) for x in range(302, 400)), max(ys) + 1))
    name = v.split("/")[-1]
    if out: print(f"{name}: {len(out)} frame(s), diameter {min(o[0] for o in out)}-{max(o[0] for o in out)} px, dark run on the window's top row {min(o[1] for o in out)}-{max(o[1] for o in out)} px")
    else: print(name, "no matching frame")

"""gap.py <wayland|x11> <video>...  when the pill and the cancel circle leave, from a 30 fps capture.
Opacity of a patch of each part, 1 = as in the first frames, 0 = as in the last ones. wayland: a dark area of the
pill left of its bars and of the circle beside its icon. x11 (no transparency, everything on black): brightness of
the pill's bars and of the circle's X icon."""
import statistics, subprocess, sys
mode = sys.argv[1]
W, H, PILL, CIRC = (420, 104, (12, 44, 27, 60), (317, 30, 326, 38)) if mode == "wayland" else (400, 124, (100, 41, 200, 43), (344, 37, 355, 47))
for v in sys.argv[2:]:
    raw = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", v, "-f", "rawvideo", "-pix_fmt", "gray", "-"], capture_output=True).stdout
    n = len(raw) // (W * H)
    def series(b):
        s = [sum(sum(raw[f * W * H + y * W + b[0]:f * W * H + y * W + b[2]]) for y in range(b[1], b[3])) for f in range(n)]
        full, end = statistics.median(s[:15]), statistics.median(s[-10:])
        return [(x - end) / ((full - end) or 1) for x in s]
    p, c = series(PILL), series(CIRC)
    ms = lambda f: round(f * 1000 / 30)
    def leave(s):
        gone = max((i for i in range(n) if s[i] > 0.05), default=-1) + 1
        start = max((i for i in range(gone) if s[i] >= 0.92), default=0) + 1
        return start, gone
    (ps, pg), (cs, cg) = leave(p), leave(c)
    print(f"{v.split('/')[-1]}: pill fades {ms(ps)}-{ms(pg)} ms, circle fades {ms(cs)}-{ms(cg)} ms, circle gone {ms(cg - pg):+d} ms after the pill")

"""quitwork.py <out.json> <quit_ms>   one dictation, then Quit of the tray menu <quit_ms> after its stop, while it is transcribed.
Uses race.py's connection to the app and an xterm that counts what is typed. The app's wpctl acts on the machine's real PipeWire, "Mute While Recording" on.
Prints what the exit left: characters pasted, History rows, WAVs, temporary files. OK = all of paste, row and WAV, or nothing at all."""
import json, os, signal, subprocess, sys, time
result, quit_ms = sys.argv[1], float(sys.argv[2]); sys.argv = ["race.py", "/dev/null", "signal", "0", "0"]
exec(open(os.path.dirname(os.path.abspath(__file__)) + "/race.py").read().split("\nx.display(); rows")[0])
clip = max((w for w in glob.glob(C + "/repo/**/en/*.wav", recursive=True) if (lambda f: f.getnframes() / f.getframerate())(wave.open(w)) < 9), key=os.path.getsize)
real = {"PATH": "/usr/bin:/bin", "XDG_RUNTIME_DIR": f"/run/user/{os.getuid()}"}
vol = lambda: subprocess.run(["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"], env=real, capture_output=True, text=True).stdout.strip()
def call(dest, path, iface, m, sig, args): return bus.call_sync(dest, path, iface, m, GLib.Variant(sig, args) if sig else None, None, 0, 3000, None).unpack()
def menus():
    for n in call("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "ListNames", None, None)[0]:
        if not n.startswith(":"): continue
        try:
            if call("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "GetConnectionUnixProcessID", "(s)", (n,))[0] != pid: continue
        except GLib.Error: continue  # a connection that just closed
        def walk(p):
            try: xml = call(n, p, "org.freedesktop.DBus.Introspectable", "Introspect", None, None)[0]
            except GLib.Error: return
            if "com.canonical.dbusmenu" in xml: yield n, p
            for c in re.findall(r'<node name="([^"]+)"', xml): yield from walk(p.rstrip("/") + "/" + c)
        yield from walk("/")
where = []
def quit_item():
    where[:] = where or list(menus())  # introspection takes a second: once is enough
    for n, p in where:
        def find_(node):
            i, props, kids = node
            if str(props.get("label", "")).replace("_", "").startswith("Quit"): return i
            for k in kids:
                if (r := find_(k)) is not None: return r
        if (i := find_(call(n, p, "com.canonical.dbusmenu", "GetLayout", "(iias)", (0, -1, []))[1])) is not None: return n, p, i
    sys.exit("no Quit item in the tray menu")
def click(q): bus.call_sync(q[0], q[1], "com.canonical.dbusmenu", "Event", GLib.Variant("(isvu)", (q[2], "clicked", GLib.Variant("i", 0), 0)), None, 0, 3000, None)

def alive():
    try: return open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError: return False
before = vol(); usr2 = lambda: os.kill(pid, signal.SIGUSR2); usr2(); end = time.time() + 15
while "MUTED" not in vol() and time.time() < end: time.sleep(.02)
r = {"quit_ms": quit_ms, "muted_while_recording": "MUTED" in vol()}; quit_item(); say(); time.sleep(.3); st = time.time() * 1000; usr2()
find("::stop called", st, 5); q = quit_item(); until(st + quit_ms)
for _ in range(20):
    try: click(q); break
    except GLib.Error: q = quit_item()
s = time.time() * 1000
while alive() and time.time() * 1000 < s + 10000: time.sleep(.005)
r["exit_ms"] = round(time.time() * 1000 - s) if not alive() else None; time.sleep(.3)
files = os.listdir(data + "/recordings") if os.path.isdir(data + "/recordings") else []
a = state(); r |= {"chars": a["chars"], "rows": a["history"], "wavs": sum(not f.startswith(".") for f in files), "temp_files": sum(f.startswith(".") for f in files), "still_muted": "MUTED" in vol()}
rel = lambda w: None if (v := find(w, st)) is None else round(v - st)
r["log_ms"] = {k: rel(w) for k, w in (("quit seen", "SHUT-02: flush"), ("transcribed", "Transcription completed"), ("pasted", "pasted successfully"), ("saved", "Saved history entry"), ("refused", "the app is exiting"), ("unmuted", "Mute removed"), ("gave up", "not settled"))}
r["OK"] = (a["chars"] > 0, r["rows"], r["wavs"], r["temp_files"]) in ((True, 1, 1, 0), (False, 0, 0, 0))
if r["still_muted"] and "MUTED" not in before: subprocess.run(["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "0"], env=real)
json.dump(r, open(result, "w")); print(r)

"""race.py <out.json> <signal|key-toggle|key-hold|smart> <repeats> <delays,ms>   cancel right after a start; no delay added in the app.
signal: SIGUSR2, then the D-Bus call of `dictus --cancel`. smart: the same, 100 ms after the paste of a Smart Mode dictation.
key-*: Ctrl+Space, then Escape, as XTEST key events; key-call: Ctrl+Space, then the D-Bus call. Checked for each attempt: the log order, the app's capture stream 2 s
later (private PipeWire graph), History rows, files in recordings/, characters that reached the xterm under the pointer."""
import glob, json, os, re, signal, sqlite3, subprocess, sys, threading, time, wave
from gi.repository import Gio, GLib
sys.dont_write_bytecode = True; H = os.environ["H"]; sys.path.insert(0, H); import mic, x
out, plan, reps, delays = sys.argv[1], sys.argv[2], int(sys.argv[3]), [float(d) for d in sys.argv[4].split(",")]
run, SC, C = (os.environ[k] for k in ("run", "SC", "C")); env = open(run + "/run.env").read()
pid = int(re.findall(r"^APP_DICTUS=(\d+)", env, re.M)[-1]); ident = re.findall(r"^IDENTIFIER=(.*)$", env, re.M)[-1]
data = f"{SC}/home/.local/share/{ident}"; g = mic.Graph(SC)
_nodes = g.nodes
def nodes(kind):  # pw-dump sometimes prints two documents when the graph changes under it: read again
    for _ in range(5):
        try: return _nodes(kind)
        except ValueError: time.sleep(.05)
    return _nodes(kind)
g.nodes = nodes
bus = Gio.DBusConnection.new_for_address_sync(re.search(r"^DBUS_SESSION_BUS_ADDRESS=(.*)$", open(SC + "/app.env").read(), re.M)[1], Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
name = ident + ".SingleInstance"
def app(flag): bus.call_sync(name, "/" + name.replace(".", "/").replace("-", "_"), "org.SingleInstance.DBus", "ExecuteCallback", GLib.Variant("(ass)", (["dictus", flag], "/")), None, 0, 40000, None)
log = max(glob.glob(data + "/logs/*.log"), key=os.path.getmtime); lines = []; cv = threading.Condition()
def tail():
    f = open(log, "rb"); f.seek(0, 2); buf = b""
    while True:
        d = f.read()
        if not d: time.sleep(.001); continue
        t = time.time() * 1000; buf += d; *ls, buf = buf.split(b"\n")
        with cv: lines.extend((t, l.decode("utf8", "replace")) for l in ls); cv.notify_all()
threading.Thread(target=tail, daemon=True).start()
def find(word, since, secs=0):
    end = time.time() + secs
    with cv:
        while True:
            for t, l in lines:
                if t >= since and word in l: return t
            if (left := end - time.time()) <= 0: return None
            cv.wait(left)
def order(word, since):
    with cv: return next((i for i, (t, l) in enumerate(lines) if t >= since and word in l), None)
def hist(): 
    c = sqlite3.connect(f"file:{data}/history.db?mode=ro", uri=True); n = c.execute("select count(*) from transcription_history").fetchone()[0]; c.close(); return n
def state(): return {"history": hist(), "wavs": len(os.listdir(data + "/recordings")) if os.path.isdir(data + "/recordings") else 0, "chars": int(open(SC + "/t.count").read().split()[0].split("=")[1])}
def until(ms):
    while (left := ms - time.time() * 1000) > 0: time.sleep((left - 1) / 1000 if left > 2 else 0)
code = {n: x.keycode(n)[1] for n in ("Control_L", "space", "Escape")}; x.x11.XFlush.argtypes = [type(x.display())] if not isinstance(x.display(), int) else [__import__("ctypes").c_void_p]
def key(n, down): x.xtst.XTestFakeKeyEvent(x.display(), code[n], down, 0); x.x11.XFlush(x.display())
ptt = json.load(open(data + "/settings_store.json"))["settings"]["push_to_talk"]
if plan.startswith("key") and ptt != (plan == "key-hold"): sys.exit(f"push to talk is {ptt}: wrong setting for {plan}")
clip = min((w for w in glob.glob(C + "/repo/**/en/*.wav", recursive=True) if (lambda f: f.getnframes() / f.getframerate())(wave.open(w)) > 1.5), key=os.path.getsize)
def say():
    subprocess.run(["/usr/bin/python3", "-I", H + "/mic.py", SC, "play", clip], stdout=subprocess.DEVNULL)
x.display(); rows = []
for n, delay in enumerate(d for _ in range(reps) for d in delays):
    r = {"plan": plan, "n": n, "delay": delay}; t = time.time() * 1000
    if plan == "smart":
        app("--toggle-post-process")
        if not find("Recording started in", t, 10): r["invalid"] = "first dictation did not record"
        time.sleep(.3); say(); t = time.time() * 1000; app("--toggle-post-process"); paste = find("pasted successfully", t, 15)
        if not paste: r["invalid"] = "no paste of the first dictation"; rows.append(r); app("--cancel"); time.sleep(3); continue
        until(paste + 100)
    before = state(); press = time.time() * 1000
    if plan.startswith("key"):
        key("Control_L", 1); key("space", 1)
        if plan != "key-hold": key("space", 0); key("Control_L", 0)
        until(press + delay); r["sent"] = time.time() * 1000 - press
        if plan == "key-call": app("--cancel")
        else: key("Escape", 1); key("Escape", 0)
    else:
        os.kill(pid, signal.SIGUSR2); until(press + delay); r["sent"] = time.time() * 1000 - press; app("--cancel")
    until(press + delay + (2300 if plan != "smart" else 2300)); rel = lambda v: None if v is None else round(v - press, 1)
    r["start"] = rel(find("::start called", press)); r["cancel"] = rel(find("Initiating operation cancellation", press)); r["done"] = rel(find("cancellation completed", press))
    r["recording"] = rel(find("Recording started for binding", press)); r["mic_after_2s"] = len(g.nodes("Stream/Input/Audio"))
    r["skipped"] = bool(find("Dropped press", press))
    seen = order("Received SIGUSR2" if not plan.startswith("key") else "::start called", press); c = order("Initiating operation cancellation", press)
    r["cancel_before_press_seen"] = not r["skipped"] and None not in (seen, c) and c < seen
    if plan == "smart" and n < 4: subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", "420x104", "-i", os.environ["DISPLAY"] + ".0+0,22", "-frames:v", "1", out[:-5] + f"-{n}.png"], stdin=subprocess.DEVNULL)
    if plan == "key-hold": key("space", 0); key("Control_L", 0); time.sleep(.6)
    after = state(); r["changed"] = {k: after[k] - before[k] for k in after if after[k] != before[k]}; r["pasted"] = bool(find("pasted successfully", press))
    if r["start"] is None and not r["skipped"]: r["invalid"] = "no start"
    app("--cancel"); time.sleep(.7); r["idle_after"] = not g.nodes("Stream/Input/Audio"); rows.append(r); json.dump(rows, open(out, "w"), indent=0)
for d in delays:
    v = [r for r in rows if r["delay"] == d and "invalid" not in r]; got = [r for r in v if r["cancel"] is not None]
    early = [r for r in got if r["cancel_before_press_seen"]]
    if early: print(f"{plan:10} {d:4.0f} ms: apart, cancel logged before the app saw the press: {len(early)}, microphone on in {sum(r['mic_after_2s'] > 0 for r in early)}")
    late = [r for r in v if r["cancel"] is None]; got = [r for r in got if r not in early]
    print(f"{plan:10} {d:4.0f} ms: valid {len(v)}, cancel received {len(got)}, microphone still on 2 s later {sum(r['mic_after_2s'] > 0 for r in got)} of {len(got)}" + (f"; no cancel received {len(late)} (microphone on in {sum(r['mic_after_2s'] > 0 for r in v if r['cancel'] is None)})" if late else "") + f"; pasted {sum(r['pasted'] for r in v)}, other changes {[r['changed'] for r in v if r['changed']]}")
print(f"{plan}: presses dropped before the start {sum(r.get('skipped', False) for r in rows)}"); bad = [r for r in rows if "invalid" in r]; print(f"{plan}: {len(rows)} attempts, invalid {len(bad)} {sorted({r['invalid'] for r in bad})}, not idle after the clean-up cancel {sum(not r.get('idle_after', True) for r in rows)}")

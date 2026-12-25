"""quit.py <out.json> <cancel|recording> <repeats>   uses race.py's connection to the app. The app's wpctl is the system's, on the machine's real PipeWire.
cancel: dictation, wait until wpctl shows MUTED, cancel, then at once Quit of the tray menu (D-Bus). recording: the same without the cancel.
One attempt per app: prints the state of the system audio before, while recording, and once the process has ended."""
import json, os, signal, subprocess, sys, time
result, what = sys.argv[1:3]; sys.argv = ["race.py", "/dev/null", "signal", "0", "0"]
src = open(os.path.dirname(os.path.abspath(__file__)) + "/race.py").read().split("\nclip = ")[0]; exec(src)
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
def quit_item():
    for n, p in menus():
        def find_(node):
            i, props, kids = node
            if str(props.get("label", "")).replace("_", "").startswith("Quit"): return i
            for k in kids:
                if (r := find_(k)) is not None: return r
        if (i := find_(call(n, p, "com.canonical.dbusmenu", "GetLayout", "(iias)", (0, -1, []))[1])) is not None: return n, p, i
    sys.exit("no Quit item in the tray menu")
def click(q): bus.call_sync(q[0], q[1], "com.canonical.dbusmenu", "Event", GLib.Variant("(isvu)", (q[2], "clicked", GLib.Variant("i", 0), 0)), None, 0, 3000, None)
before = vol(); t = time.time() * 1000; os.kill(pid, signal.SIGUSR2); end = time.time() + 15
while "MUTED" not in vol() and time.time() < end: time.sleep(.02)
r = {"plan": what, "before": before, "recording": vol(), "mic_on": len(g.nodes("Stream/Input/Audio")) > 0}; q = quit_item(); c = time.time() * 1000  # the menu is rebuilt when a recording starts or ends
if what == "cancel": app("--cancel")
for _ in range(20):
    try: click(q); break
    except GLib.Error as e: r["menu_read_again"] = e.message[:200]; q = quit_item()
s = time.time() * 1000; r["cancel_to_quit_ms"] = round(s - c, 1)
def alive():
    try: return open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError: return False
while alive() and time.time() * 1000 < s + 10000: time.sleep(.005)
r["exit_ms"] = round(time.time() * 1000 - s) if not alive() else None; time.sleep(.3); r["after"] = vol(); r["still_muted"] = "MUTED" in r["after"]
r["log"] = [l.split("] ", 1)[-1][:90] for _, l in list(lines) if "Mute " in l or "SHUT" in l or "Exiting" in l][-5:]
if r["still_muted"] and "MUTED" not in before: subprocess.run(["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "0"], env=real)
json.dump(r, open(result, "w")); print(r)

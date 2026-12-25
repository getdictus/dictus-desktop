"""mute.py <out.json> mute   "Mute While Recording" with a private null sink and a stand-in for wpctl (SHIM: its folder)
3 dictations: muted after the start sound, unmuted before the end sound. 3 with the unmute stuck until the paste: the text comes at once, the end sound after the unmute. 3 cancels: the capture stream goes, then the unmute.
3 cancels while the mute command hangs: the capture stream must go all the same, and the sink must not stay muted afterwards."""
import json, os, signal, subprocess, sys, time
result = sys.argv[1]; S = os.environ["SHIM"]; sys.argv = ["race.py", "/dev/null", "signal", "0", "0"]
exec(open(os.path.dirname(os.path.abspath(__file__)) + "/race.py").read().split("\nx.display(); rows")[0])
_say = say
def say():  # caplink.py can miss a stream when the graph changes under it: check the link first
    subprocess.run(["/usr/bin/python3", "-I", H + "/mic.py", SC, "link", "10"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=20); _say()
usr2 = lambda: os.kill(pid, signal.SIGUSR2); on = lambda: len(g.nodes("Stream/Input/Audio")) > 0; rows = []
sink = g.node_id("Audio/Sink", mic.SINK); open(S + "/sink", "w").write(str(sink)); open(S + "/log", "w").close()
setting = lambda: json.load(open(data + "/settings_store.json"))["settings"]
if not setting().get("mute_while_recording"): sys.exit("mute_while_recording is off")
def muted(): return "true" in subprocess.run(["pw-cli", "enum-params", str(sink), "Props"], env=g.env, capture_output=True, text=True).stdout.split("Props:mute")[1][:80]
def cmds(since): return [(int(t), w, v) for t, w, v in (l.split() for l in open(S + "/log")) if int(t) >= since]
def wait(f, secs):
    end = time.time() + secs
    while time.time() < end:
        if v := f(): return v
        time.sleep(.01)
def cmd(what, v, since, secs=5): return wait(lambda: next((t for t, w, a in cmds(since) if w == what and a == v), None), secs)
rel = lambda v, t: None if v is None else round(v - t)
for _ in range(3):
    b = state(); t = time.time() * 1000; usr2(); m = cmd("end", "1", t); is_muted = muted(); say(); time.sleep(.3); st = time.time() * 1000; usr2()
    ok = find("pasted successfully", st, 30); snd = find("End feedback after paste", st, 5); u = cmd("end", "0", st); time.sleep(1); a = state()
    rows.append({"plan": "dictate", "start_sound": rel(find("Start feedback after press", t), t), "muted": rel(m, t), "sink_muted": is_muted, "unmuted_after_stop": rel(u, st), "end_sound_after_stop": rel(snd, st), "unmuted_before_end_sound": bool(u and snd and u <= snd), "pasted": bool(ok), "sink_muted_after": muted(), **{k: a[k] - b[k] for k in a}})
for _ in range(3):  # the unmute hangs until the text is pasted
    b = state(); t = time.time() * 1000; usr2(); cmd("end", "1", t); say(); time.sleep(.3); open(S + "/hang", "w").close(); st = time.time() * 1000; usr2()
    ok = find("pasted successfully", st, 30); hung = not cmd("end", "0", st, .05); early = find("Queued End sound", st); os.remove(S + "/hang")
    snd = find("Queued End sound", st, 3); u = cmd("end", "0", st); time.sleep(1); a = state()
    rows.append({"plan": "dictate, unmute hangs", "pasted": bool(ok), "still_muted_at_paste": hung, "end_sound_before_unmute": bool(early), "unmuted_after_stop": rel(u, st), "end_sound_after_stop": rel(snd, st), "sink_muted_after": muted(), **{k: a[k] - b[k] for k in a}})
for hang in (False, True):
    for _ in range(3):
        b = state(); t = time.time() * 1000
        if hang: open(S + "/hang", "w").close()
        usr2(); cmd("begin" if hang else "end", "1", t); time.sleep(.2); before = on(); c = time.time() * 1000; app("--cancel")
        gone = wait(lambda: (not on()) and time.time() * 1000, 4); still = os.path.exists(S + "/hang") and not cmd("end", "1", t, 0.05)
        if hang: os.remove(S + "/hang")
        u = cmd("end", "0", c); time.sleep(.5); a = state(); order_ = [w + v for _, w, v in cmds(t)]
        rows.append({"plan": "cancel, mute command hangs" if hang else "cancel", "recording_before": before, "capture_gone_after_cancel": rel(gone, c), "command_still_hung_then": still, "unmuted_after_cancel": rel(u, c), "commands": order_, "sink_muted_after": muted(), "changed": {k: a[k] - b[k] for k in a if a[k] != b[k]}})
print(*rows, sep="\n"); json.dump(rows, open(result, "w"), indent=0)

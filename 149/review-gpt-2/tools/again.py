"""again.py <out.json> <again|dictate>   uses race.py's connection to the app, its log and its capture stream
again:   press, cancel 100 ms later (recording) or at once (still starting), then a new press 0, 5, 10 or 50 ms after the
         cancel call returned. Expected: the new press records. Checked 2 s later; order taken from the app's log.
dictate: 3 normal dictations; characters that reached the xterm, History rows, files in recordings/."""
import json, os, signal, subprocess, sys, time
result, what = sys.argv[1:3]; sys.argv = ["race.py", "/dev/null", "signal", "0", "0"]
exec(open(os.path.dirname(os.path.abspath(__file__)) + "/race.py").read().split("\nx.display(); rows")[0])
usr2 = lambda: os.kill(pid, signal.SIGUSR2); on = lambda: len(g.nodes("Stream/Input/Audio")) > 0; rows = []
def nth(word, since, n):
    with cv: v = [t for t, l in lines if t >= since and word in l]
    return round(v[n] - since, 1) if len(v) > n else None
def again(before, gap):
    b = state(); t = time.time() * 1000; usr2(); until(t + before); app("--cancel"); c = time.time() * 1000; until(c + gap); usr2(); p = time.time() * 1000; time.sleep(2)
    r = {"cancel_after_first_press": before, "press_after_cancel": gap, "records": on(), "presses_seen": sum(l_t >= t and "Received SIGUSR2" in l for l_t, l in list(lines)), "second_press_sent": round(p - t, 1), "cancel": nth("Initiating operation", t, 0), "second_press_seen": nth("Received SIGUSR2", t, 1), "recording": [nth("Recording started for", t, i) for i in (0, 1)]}
    a = state(); r["changed"] = {k: a[k] - b[k] for k in a if a[k] != b[k]}; app("--cancel"); time.sleep(1); r["idle_after"] = not on(); return r
def dictate():
    b = state(); t = time.time() * 1000; usr2(); find("Recording started in", t, 10); time.sleep(.3); say(); time.sleep(.3); usr2(); ok = find("pasted successfully", t, 30); time.sleep(1.5); a = state()
    return {"pasted": bool(ok), **{k: a[k] - b[k] for k in a}}
if what == "dictate": rows = [dictate() for _ in range(3)]; print(*rows, sep="\n")
else:
    usr2(); find("Recording started in", 0, 20); app("--cancel"); time.sleep(2)
    for before in (100, 0):
        for gap in (0, 5, 10, 50):
            v = [again(before, gap) for _ in range(10)]; rows += v
            print(f"cancel {before:3} ms after a press, new press {gap:2} ms after the cancel: records {sum(r['records'] for r in v)} of {len(v)}; both presses seen {sum(r['presses_seen'] == 2 for r in v)}; idle after a last cancel {sum(r['idle_after'] for r in v)}; other changes {[r['changed'] for r in v if r['changed']]}")
json.dump(rows, open(result, "w"), indent=0)

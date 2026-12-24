"""again.py <app-pid> <log-dir> <delay ms>   waits for the end of the dictation in progress (the paste, after which the
app hides the overlay), then presses SIGUSR2 (the app's documented "toggle transcription" trigger) <delay> ms later.
Prints epoch times in ms, to line up with the video."""
import glob, os, signal, sys, time
pid, logs, delay = int(sys.argv[1]), sys.argv[2], float(sys.argv[3]) / 1000
size = lambda: {f: os.path.getsize(f) for f in glob.glob(logs + "/*.log")}
seen = size(); end = time.time() + 60
def wait(word):
    while time.time() < end:
        for f, n in size().items():
            if n > seen.get(f, 0):
                with open(f, "rb") as h: h.seek(seen.get(f, 0)); new = h.read()
                if word in new: return time.time()
        time.sleep(0.004)
    sys.exit("no " + word.decode())
t = wait(b"Text pasted successfully"); print(f"paste_ms={t * 1000:.0f}", flush=True)
if delay >= 0:
    time.sleep(max(0, t + delay - time.time())); os.kill(pid, signal.SIGUSR2); print(f"press_ms={time.time() * 1000:.0f}", flush=True)

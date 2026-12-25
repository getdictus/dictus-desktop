"""caplink.py <helpers> <scratch>   links every new capture stream of the app to the virtual microphone as it appears"""
import json, os, select, subprocess, sys, time
sys.dont_write_bytecode = True; sys.path.insert(0, sys.argv[1]); import mic
g = mic.Graph(sys.argv[2]); src = g.source_id(); mon = subprocess.Popen(["pw-dump", "--monitor", "--no-colors"], env=g.env, stdout=subprocess.PIPE)
fd = mon.stdout.fileno(); dec = json.JSONDecoder(); buf = ""; done = set()
while os.path.isdir(sys.argv[2]) and mon.poll() is None:
    if not select.select([fd], [], [], .2)[0]: continue
    c = os.read(fd, 1 << 16)
    if not c: break
    buf += c.decode(errors="replace")
    while True:
        buf = buf.lstrip()
        try: objs, end = dec.raw_decode(buf)
        except ValueError: break
        buf = buf[end:]
        for o in objs if isinstance(objs, list) else []:
            p = ((o or {}).get("info") or {}).get("props") or {}; s = p.get("object.serial", o.get("id"))
            if o.get("type") == "PipeWire:Interface:Node" and p.get("media.class") == "Stream/Input/Audio" and s not in done:
                done.add(s); t = time.monotonic()
                try:
                    ins = g.with_ports(o["id"], "input", mic.DSP_FORMAT, t + 5); n = sum(g.run("pw-link", str(a), str(b), check=False).returncode == 0 for a in g.ports(src, "output") for b in ins)
                    print(f"linked {o['id']} links={n} {1000 * (time.monotonic() - t):.0f} ms", flush=True)
                except SystemExit: print("stream went away", flush=True)
mon.terminate()

#!/usr/bin/python3 -I
"""Copy files out of the dictus-win VM through the QEMU guest agent, in 512 KiB chunks (larger replies exceed what virsh accepts).

  vm-pull.py <guest-dir> <host-dir> <name>...
"""
import base64
import json
import os
import subprocess
import sys

DOM = "dictus-win"


def qga(obj):
    out = subprocess.run(["virsh", "-c", "qemu:///system", "qemu-agent-command", DOM, json.dumps(obj)],
                         capture_output=True, text=True, check=True).stdout
    return json.loads(out)["return"]


def pull(src, dst):
    h = qga({"execute": "guest-file-open", "arguments": {"path": src, "mode": "rb"}})
    size = 0
    try:
        with open(dst, "wb") as f:
            while True:
                r = qga({"execute": "guest-file-read", "arguments": {"handle": h, "count": 512 << 10}})
                data = base64.b64decode(r["buf-b64"])
                f.write(data)
                size += len(data)
                if r.get("eof") or not data:
                    break
    finally:
        qga({"execute": "guest-file-close", "arguments": {"handle": h}})
    print(f"pulled {os.path.basename(dst)} {size} bytes")


if len(sys.argv) < 4:
    sys.exit(__doc__)
guest_dir, host_dir = sys.argv[1].rstrip("\\"), sys.argv[2]
os.makedirs(host_dir, exist_ok=True)
for name in sys.argv[3:]:
    pull(f"{guest_dir}\\{name}", os.path.join(host_dir, name))

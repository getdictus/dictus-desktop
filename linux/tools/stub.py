"""stub.py   OpenAI-compatible stand-in on 127.0.0.1:11434 (the app's default "Custom (local)" URL), so that a Smart Mode
runs with no model, key or outside service. Answers after 1.5 s with a fixed text; never prints a request body."""
import json, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
class H(BaseHTTPRequestHandler):
    def reply(self, obj):
        b = json.dumps(obj).encode(); self.send_response(200); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self): self.reply({"object": "list", "data": [{"id": "stub-model", "object": "model"}]})
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0))); time.sleep(1.5)
        self.reply({"choices": [{"message": {"role": "assistant", "content": "Fixed reply from the stub."}}]})
    def log_message(self, fmt, *a): print(time.strftime("%T"), self.command, self.path, flush=True)
ThreadingHTTPServer(("127.0.0.1", 11434), H).serve_forever()

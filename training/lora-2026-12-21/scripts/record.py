"""Pass-through proxy 8081 -> llama-server 8080. Appends each reply message (with reasoning_content)
to <dir>/<case>.jsonl; <case> is read from <dir>/current. usage: record.py <dir>"""
import http.server, json, sys, urllib.request
D = sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        req = urllib.request.Request("http://127.0.0.1:8080" + self.path, body, {"Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=600) as r: out = r.read()
        with open(f"{D}/{open(f'{D}/current').read().strip()}.jsonl", "a") as f:
            f.write(json.dumps(json.loads(out)["choices"][0]["message"]) + "\n")
        self.send_response(200); self.send_header("Content-Length", str(len(out))); self.end_headers(); self.wfile.write(out)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8081), H).serve_forever()

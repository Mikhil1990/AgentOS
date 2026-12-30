#!/usr/bin/python3
import json, sys, http.server
p = int(sys.argv[sys.argv.index("--port") + 1])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s): s.send_response(200); s.send_header("Content-Type", "application/json"); s.send_header("Content-Length", "15"); s.send_header("Connection", "close"); s.end_headers(); s.wfile.write(b'{"status":"ok"}')
    protocol_version = "HTTP/1.1"
    # Always the same step, so that a request gets stuck.
    def do_POST(s):
        s.rfile.read(int(s.headers["Content-Length"]))
        call = {"index": 0, "function": {"name": "files.find", "arguments": json.dumps({"query": "gardener"})}}
        b = ("data: " + json.dumps({"choices": [{"delta": {"tool_calls": [call]}, "finish_reason": "tool_calls"}]}) + "\n\ndata: [DONE]\n\n").encode()
        s.send_response(200); s.send_header("Content-Length", str(len(b))); s.send_header("Connection", "close"); s.end_headers(); s.wfile.write(b)
    def log_message(s, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", p), H).serve_forever()

#!/usr/bin/python3
import sys, http.server
p = int(sys.argv[sys.argv.index("--port") + 1])
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s): s.send_response(200); s.send_header("Content-Type", "application/json"); s.send_header("Content-Length", "15"); s.send_header("Connection", "close"); s.end_headers(); s.wfile.write(b'{"status":"ok"}')
    protocol_version = "HTTP/1.1"
    do_POST = do_GET
    def log_message(s, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", p), H).serve_forever()

"""A fake GitHub release server for tests/install/run.sh, on 127.0.0.1.

Serves the files under ROOT by path. Beside a file, `<path>.status` holds a status code
to answer with instead (the file is then the body, if there is one), and `<path>.location`
an address to redirect to (302; a path is made absolute with the request's Host). Writes
the port it listens on to PORTFILE. Reads files on each request, so a test may change
them between runs.

    python3 -I server.py ROOT PORTFILE
"""

import http.server
import os
import sys

ROOT = os.path.abspath(sys.argv[1])
PORTFILE = sys.argv[2]


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, body_wanted):
        path = os.path.normpath(self.path.split("?", 1)[0]).lstrip("/")
        file = os.path.join(ROOT, path)
        if not os.path.abspath(file).startswith(ROOT + os.sep):
            self.send_error(404)
            return
        if os.path.isfile(file + ".location"):
            with open(file + ".location") as f:
                location = f.read().strip()
            if location.startswith("/"):
                location = "http://%s%s" % (self.headers.get("Host"), location)
            self.send_response(302)
            self.send_header("Location", location)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        status = 200
        if os.path.isfile(file + ".status"):
            with open(file + ".status") as f:
                status = int(f.read().strip())
        body = b""
        if os.path.isfile(file):
            with open(file, "rb") as f:
                body = f.read()
        elif status == 200:
            status, body = 404, b'{"message":"Not Found"}'
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if body_wanted:
            self.wfile.write(body)

    def do_GET(self):
        self.answer(True)

    def do_HEAD(self):
        self.answer(False)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
with open(PORTFILE + ".tmp", "w") as f:
    f.write(str(server.server_address[1]))
os.rename(PORTFILE + ".tmp", PORTFILE)
server.serve_forever()

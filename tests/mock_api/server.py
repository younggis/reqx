"""ApiForge 端到端测试用本地 HTTP 服务（仅标准库）。"""

import json
import sys
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def _send(self, status, payload, content_type="application/json", extra_headers=None):
        if isinstance(payload, (dict, list)):
            body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        else:
            body = str(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Access-Control-Allow-Origin", "*")
        for key, value in (extra_headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parsed = urlparse(self.path)
        path = parsed.path
        query = parse_qs(parsed.query)

        if path == "/api/health":
            return self._send(200, {"status": "ok", "service": "apiforge-mock"})
        if path == "/api/users":
            page = int(query.get("page", ["1"])[0])
            return self._send(200, {
                "page": page,
                "users": [
                    {"id": i, "name": f"User {i}", "email": f"user{i}@example.com"}
                    for i in range(1, 4)
                ],
            })
        if path == "/api/headers":
            return self._send(200, {
                key: value for key, value in self.headers.items()
                if key.lower() in ("authorization", "content-type", "x-trace-id", "user-agent")
            })
        if path == "/api/status/500":
            return self._send(500, {"error": "internal server error", "code": "E500"})
        if path == "/api/delay":
            ms = int(query.get("ms", ["120"])[0])
            time.sleep(ms / 1000.0)
            return self._send(200, {"delayed_ms": ms})
        if path == "/api/xml":
            return self._send(200, "<users><user id='1'>Alice</user></users>", "application/xml")
        if path == "/api/sse":
            count = int(query.get("count", ["5"])[0])
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-cache")
            self.send_header("Connection", "close")
            self.end_headers()
            for i in range(1, count + 1):
                self.wfile.write(f"event: message\ndata: {{\"seq\":{i}}}\n\n".encode("utf-8"))
                self.wfile.flush()
                time.sleep(0.05)
            return
        return self._send(404, {"error": "not found", "path": path})

    def do_POST(self):
        parsed = urlparse(self.path)
        if parsed.path == "/api/users":
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length).decode("utf-8") if length else "{}"
            try:
                body = json.loads(raw)
            except json.JSONDecodeError:
                body = {"raw": raw}
            body["id"] = str(uuid.uuid4())
            return self._send(201, {"created": body})
        return self._send(404, {"error": "not found"})


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18771
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"mock api listening on http://127.0.0.1:{port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()

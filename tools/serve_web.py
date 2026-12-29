"""Локальный сервер web-версии ShatMat: python tools/serve_web.py [порт].

Раздаёт docs/web с MIME application/wasm (обычный http.server его может не знать).
Открой http://127.0.0.1:8123/
"""
import http.server, os, socketserver, sys

ROOT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "docs", "web")
PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8123

class H(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map,
                      ".wasm": "application/wasm", ".js": "text/javascript"}
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=ROOT, **kw)
    def log_message(self, *a):
        pass

class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True
    # По умолчанию backlog 5: браузер открывает пачку соединений на 32
    # картинки доски, и лишние запросы отбиваются (часть фигур «битая»).
    request_queue_size = 128

if __name__ == "__main__":
    with Server(("127.0.0.1", PORT), H) as s:
        print("ShatMat web: http://127.0.0.1:%d/" % PORT, flush=True)
        s.serve_forever()

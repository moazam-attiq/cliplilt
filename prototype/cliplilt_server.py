#!/usr/bin/env python3
"""ClipLilt two-way clipboard prototype (macOS, standard library only).

GET  /<token>/ping   -> {"ok": true}
POST /<token>/push   {"text": "..."}  iPhone -> Mac clipboard
GET  /<token>/pull   -> {"ok": true, "text": "..."}  Mac clipboard -> iPhone

The token is read from CLIPLILT_TOKEN, then ~/.cliplilt_token, else generated.
"""
import hmac
import json
import os
import re
import secrets
import socket
import subprocess
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PORT = int(os.environ.get("CLIPLILT_PORT", "8765"))
TOKEN_FILE = Path.home() / ".cliplilt_token"
MAX_BYTES = 1_000_000
# pbcopy/pbpaste corrupt emoji and Urdu text without a UTF-8 locale.
UTF8_ENV = {**os.environ, "LC_ALL": "en_US.UTF-8"}


def load_token():
    token = os.environ.get("CLIPLILT_TOKEN", "").strip()
    if not token and TOKEN_FILE.exists():
        token = TOKEN_FILE.read_text().strip()
    if not token:
        token = secrets.token_urlsafe(24)
    if not re.fullmatch(r"[A-Za-z0-9_-]{16,}", token):
        sys.exit("Token must be 16+ characters: letters, digits, _ or -")
    TOKEN_FILE.touch(mode=0o600)
    TOKEN_FILE.chmod(0o600)
    TOKEN_FILE.write_text(token)
    return token


def write_clipboard(text):
    subprocess.run(["pbcopy"], input=text.encode("utf-8"), env=UTF8_ENV, check=True, timeout=5)


def read_clipboard():
    out = subprocess.run(["pbpaste"], capture_output=True, env=UTF8_ENV, check=True, timeout=5)
    return out.stdout.decode("utf-8", "replace")


def lan_ip():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        try:
            s.connect(("192.0.2.1", 9))  # sends nothing, only picks the outgoing interface
            return s.getsockname()[0]
        except OSError:
            return "127.0.0.1"


class Handler(BaseHTTPRequestHandler):
    timeout = 10

    def reply(self, status, **body):
        data = json.dumps(body, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)
        note = body.get("error") or "ok"
        print(f"{self.client_address[0]}  {self.command} {self.action or '?'}  {status}  {note}", flush=True)

    def route(self):
        """Return the action name, or None after replying with an error."""
        self.action = None
        parts = self.path.split("?")[0].strip("/").split("/")
        if len(parts) != 2 or not hmac.compare_digest(parts[0].encode(), TOKEN.encode()):
            self.reply(404, ok=False, error="wrong token or path")
            return None
        self.action = parts[1]
        return self.action

    def do_GET(self):
        action = self.route()
        if action is None:
            return
        if action == "ping":
            return self.reply(200, ok=True)
        if action != "pull":
            return self.reply(404, ok=False, error="GET supports ping and pull")
        try:
            text = read_clipboard()
        except (OSError, subprocess.SubprocessError) as e:
            return self.reply(500, ok=False, error=f"pbpaste failed: {type(e).__name__}")
        if not text:
            return self.reply(404, ok=False, error="Mac clipboard has no text")
        self.reply(200, ok=True, text=text)

    def do_POST(self):
        action = self.route()
        if action is None:
            return
        if action != "push":
            return self.reply(404, ok=False, error="POST supports push only")
        try:
            size = int(self.headers.get("Content-Length", ""))
        except ValueError:
            return self.reply(411, ok=False, error="Content-Length missing")
        if not 0 <= size <= MAX_BYTES:
            return self.reply(413, ok=False, error="text is over 1 MB")
        try:
            body = json.loads(self.rfile.read(size))
        except ValueError:
            return self.reply(400, ok=False, error="body is not valid JSON")
        if not isinstance(body, dict) or "text" not in body:
            keys = list(body) if isinstance(body, dict) else type(body).__name__
            return self.reply(400, ok=False, error=f"key 'text' missing, got {keys}")
        text = body["text"]
        if not isinstance(text, str) or not text:
            return self.reply(400, ok=False, error="'text' is empty or not a string")
        try:
            write_clipboard(text)
        except (OSError, subprocess.SubprocessError) as e:
            return self.reply(500, ok=False, error=f"pbcopy failed: {type(e).__name__}")
        self.reply(200, ok=True, chars=len(text))

    def log_message(self, *args):
        pass  # the default log would print the token


if __name__ == "__main__":
    TOKEN = load_token()
    try:
        server = ThreadingHTTPServer(("0.0.0.0", PORT), Handler)
    except OSError as e:
        sys.exit(f"Cannot use port {PORT} ({e.strerror}). Stop the old server first.")
    base = f"http://{lan_ip()}:{PORT}/{TOKEN}"
    print(f"Send URL:     {base}/push\nReceive URL:  {base}/pull\nCtrl+C to stop\n", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nStopped")

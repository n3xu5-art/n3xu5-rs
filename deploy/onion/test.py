#!/usr/bin/env python3
"""Runs the onion's Caddyfile, in the image and with the limits compose.yml gives it, in front of a
stand-in for n3xu5d, and checks what gets through. Needs Docker. Changes nothing outside a temp folder.

    python3 -I deploy/onion/test.py
"""
import http.client, http.server, json, os, pathlib, socket, subprocess, sys, tempfile, threading, time

HERE = pathlib.Path(__file__).resolve().parent
NAME = f"onion-web-test-{os.getpid()}"
IMAGE = next(l.split()[1] for l in (HERE / "compose.yml").read_text().splitlines() if "image: caddy" in l)
seen = []


class N3xu5d(http.server.BaseHTTPRequestHandler):
    """Answers everything, remembers what it was asked, and sends back what must not get out."""

    def answer(self):
        seen.append((self.command, self.path, {k.lower(): v for k, v in self.headers.items()}))
        moved = {"/learn/": "/learn", "/learn/a": "https://n3xu5.art/learn/a/?x=1",
                 "/learn/away": "https://sso.n3xu5.art/login", "/learn/evil": "https://n3xu5.art.example/x"}
        self.send_response(308 if self.path in moved else 200)
        if self.path in moved:
            self.send_header("Location", moved[self.path])
        self.send_header("Set-Cookie", "__Host-n3xu5_session=secret; Secure; Path=/")
        self.send_header("Strict-Transport-Security", "max-age=31536000")
        self.send_header("Content-Security-Policy", "default-src 'self'")
        self.send_header("Content-Length", "2")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(b"ok")

    do_GET = do_HEAD = do_POST = do_PUT = do_DELETE = do_OPTIONS = answer
    log_message = lambda *a: None


def ask(sock, path, method="GET", **headers):
    c = http.client.HTTPConnection("x")
    c.sock = socket.socket(socket.AF_UNIX)
    c.sock.settimeout(5)
    c.sock.connect(sock)
    c.request(method, path, headers={"Host": "n3xu5abc.onion", **{k.replace("_", "-"): v for k, v in headers.items()}})
    r = c.getresponse()
    body = r.read().decode()
    c.close()
    return r.status, {k.lower(): v for k, v in r.getheaders()}, body


def main():
    fails = []

    def check(what, ok, got=""):
        print(("ok    " if ok else "FAIL  ") + what + ("" if ok else f"  (got {got!r})"))
        ok or fails.append(what)

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), N3xu5d)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as tmp:
        os.chmod(tmp, 0o777)
        sock = f"{tmp}/web.sock"
        subprocess.run(["docker", "run", "-d", "--rm", "--name", NAME, "--network", "host", "--user", "10002:10002",
                        "--read-only", "--cap-drop", "ALL",
                        "--security-opt", "no-new-privileges:true",
                        "--tmpfs", "/config:uid=10002", "--tmpfs", "/data:uid=10002", "-e", f"N3XU5D=127.0.0.1:{server.server_port}",
                        "-v", f"{HERE}/Caddyfile:/etc/caddy/Caddyfile:ro", "-v", f"{tmp}:/run/onion", IMAGE],
                       check=True, stdout=subprocess.DEVNULL)
        try:
            for _ in range(50):
                if os.path.exists(sock):
                    break
                time.sleep(0.2)
            else:
                sys.exit("Caddy didn't start:\n" + subprocess.run(["docker", "logs", NAME], capture_output=True, text=True).stderr)

            for p in ["/", "/news", "/news.atom", "/news/2027-02-28-a-post", "/learn", "/learn/your-keys/",
                      "/learn/your-keys/main.js", "/games", "/games/four?m=334", "/sneakernet",
                      "/finances", "/terms", "/privacy", "/credits", "/canary", "/canary.asc", "/canary/key.asc", "/canary/archive",
                      "/canary/archive/2026-12-30T184654Z.asc", "/theme.css",
                      "/datefmt.mjs", "/fonts/ObelMono-1.001-VF.woff2", "/.well-known/security.txt"]:
                n = len(seen)
                s, _, _ = ask(sock, p)
                check(f"public: {p}", s == 200 and len(seen) == n + 1 and seen[-1][1] == p, (s, seen[n:]))

            for p in ["/sso/login", "/login", "/admin", "/account", "/mail", "/api/cal/events", "/hub", "/files", "/watch",
                      "/sneakernet/drop", "/sneakernet/drop.tar", "/mcp", "/tls/ask?domain=x", "/join", "/support", "/board",
                      "/.well-known/openid-configuration", "/learning", "/gamesx", "/learn/../admin", "/learn/%2e%2e/admin",
                      "//admin", "/games/..%2fadmin", "/learn/..;/admin"]:
                n = len(seen)
                s, h, body = ask(sock, p)
                sent = [x[1] for x in seen[n:]]
                # A path with an encoded ".." may only pass on as it came, never tidied into another page.
                check(f"kept off: {p}", s == 404 and not sent or sent == [p] and p.startswith(("/learn/", "/games/")) , (s, sent))
            s, h, body = ask(sock, "/sso/login")
            check("a closed page says where to go", "https://n3xu5.art" in body and h["content-type"].startswith("text/plain"), (h, body))

            for m in ["POST", "PUT", "DELETE", "OPTIONS"]:
                n = len(seen)
                s, _, _ = ask(sock, "/games", m)
                check(f"read-only: {m}", s == 404 and len(seen) == n, s)
            check("HEAD works", ask(sock, "/", "HEAD")[0] == 200)

            _, h, _ = ask(sock, "/", Cookie="__Host-n3xu5_session=x", Authorization="Bearer x", X_Forwarded_For="1.2.3.4",
                          X_Real_IP="1.2.3.4", Forwarded="for=1.2.3.4", X_Forwarded_Host="evil.example")
            got = seen[-1][2]
            check("n3xu5d sees its own name", got["host"] == "n3xu5.art", got)
            check("no cookie or token goes in", "cookie" not in got and "authorization" not in got, got)
            check("a visitor can't claim an address", got.get("x-forwarded-for") == "onion" and "1.2.3.4" not in json.dumps(got), got)
            check("no cookie comes out", "set-cookie" not in h, h)
            check("no HTTPS-only rule comes out", "strict-transport-security" not in h, h)
            check("the page's own protections stay", h.get("content-security-policy") == "default-src 'self'", h)

            for p, want in {"/learn/": "/learn", "/learn/a": "/learn/a/?x=1", "/learn/away": "https://sso.n3xu5.art/login",
                            "/learn/evil": "https://n3xu5.art.example/x"}.items():
                got = ask(sock, p)[1].get("location")
                check(f"redirect from {p}", got == want, got)

            server.shutdown(); server.server_close()
            s, _, body = ask(sock, "/")
            check("n3xu5d down: an error, no details", s == 502 and not body, (s, body))
        finally:
            subprocess.run(["docker", "stop", "-t", "2", NAME], stdout=subprocess.DEVNULL)
    print(f"\n{'FAILED: ' + str(len(fails)) if fails else 'all passed'}")
    return bool(fails)


if __name__ == "__main__":
    sys.exit(main())

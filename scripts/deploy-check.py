#!/usr/bin/env python3
"""End-to-end check of a running n3xu5d deployment (docs/TEST-DEPLOY.md): discovery, then a
member signing in at the co-op site through the IdP and back, the hub, a board post, and a
guest support ticket.

    # against the real hostnames (the weekend test):
    DEPLOY_CHECK_PASSWORD=… scripts/deploy-check.py --handle nova
    # against a local n3xu5d in production mode (the rehearsal), Host headers set by hand:
    DEPLOY_CHECK_PASSWORD=… scripts/deploy-check.py --handle nova --local http://127.0.0.1:8091

The password comes from the environment and is never printed. Cookies are handled by hand,
because the session cookies are `Secure` and the local run is plain HTTP. Exits 1 on the first
failed check.
"""

import argparse
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

IDP, SITE = "sso.n3xu5.art", "beta.n3xu5.art"


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k):
        return None


OPENER = urllib.request.build_opener(NoRedirect)


class Browser:
    """Requests to the two hosts, keeping each host's cookies (host-only, like a browser)."""

    def __init__(self, local):
        self.local = local
        self.jar = {IDP: {}, SITE: {}}

    def send(self, host, path, form=None):
        base = self.local or f"https://{host}"
        data = urllib.parse.urlencode(form).encode() if form is not None else None
        req = urllib.request.Request(base + path, data=data)
        if self.local:
            req.add_header("Host", host)
        if form is not None:
            req.add_header("Content-Type", "application/x-www-form-urlencoded")
        cookies = "; ".join(f"{k}={v}" for k, v in self.jar[host].items() if v)
        if cookies:
            req.add_header("Cookie", cookies)
        try:
            r = OPENER.open(req, timeout=20)
            status, headers, body = r.status, r.headers, r.read()
        except urllib.error.HTTPError as e:
            status, headers, body = e.code, e.headers, e.read()
        for c in headers.get_all("Set-Cookie") or []:
            k, v = c.split(";", 1)[0].split("=", 1)
            self.jar[host][k] = "" if "Max-Age=0" in c else v
        return status, headers.get("Location"), body.decode("utf-8", "replace")

    def follow(self, url):
        """GET an absolute URL on one of the two hosts."""
        u = urllib.parse.urlsplit(url)
        return self.send(u.hostname, u.path + (f"?{u.query}" if u.query else ""))


def check(ok, what):
    print(("  ok   " if ok else "  FAIL ") + what)
    if not ok:
        sys.exit(1)


def meta_refresh(body):
    m = re.search(r'http-equiv="refresh" content="0;url=([^"]+)"', body)
    return m and m.group(1).replace("&#38;", "&").replace("&amp;", "&")


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--handle", required=True)
    p.add_argument("--local", help="base URL of a local n3xu5d (Host headers set by hand)")
    a = p.parse_args()
    password = os.environ.get("DEPLOY_CHECK_PASSWORD")
    if not password:
        sys.exit("set DEPLOY_CHECK_PASSWORD")
    b = Browser(a.local)

    s, _, body = b.send(IDP, "/.well-known/openid-configuration")
    check(s == 200 and f'"issuer":"https://{IDP}"' in body, f"discovery names https://{IDP}")
    s, _, body = b.send(IDP, "/oidc/jwks.json")
    check(s == 200 and '"ES256"' in body and '"d"' not in body, "the JWKS has a public ES256 key only")

    s, _, body = b.send(SITE, "/sso")
    check(s == 200 and 'href="/sso/login"' in body and 'type="password"' not in body,
          "signed out, the site offers sign-in at the IdP and no password field")
    s, loc, _ = b.send(SITE, "/sso/login")
    check(s == 303 and loc.startswith(f"https://{IDP}/oidc/authorize?"), "the site sends you to the IdP")
    s, loc, _ = b.follow(loc)
    check(s == 303 and loc.startswith("/login?return_to="), "the IdP asks you to sign in")
    s, _, body = b.send(IDP, loc)
    m = re.search(r'name="return_to" value="([^"]+)"', body)
    check(s == 200 and m, "the IdP login page")
    return_to = m.group(1).replace("&#38;", "&").replace("&amp;", "&")
    s, loc, body = b.send(IDP, "/login", {"handle": a.handle, "password": password, "return_to": return_to})
    nxt = loc or meta_refresh(body)
    if nxt == "/verify":
        sys.exit(f"  {a.handle} has a second factor: finish this run in a browser (the script stops at passwords)")
    if nxt == "/":
        sys.exit(f"  {a.handle} must set up a second factor first (the crew/admin floor): do that in a browser,"
                 " or run this check as a plain member")
    check(bool(nxt) and nxt.startswith("/oidc/authorize?"), "password accepted, on to the code")
    s, loc, _ = b.send(IDP, nxt)
    check(s == 303 and loc.startswith(f"https://{SITE}/auth/callback?code="), "the IdP sends a code back to the site")
    s, _, body = b.follow(loc)
    check(s == 200 and b.jar[SITE].get("n3xu5_session"), "the site starts its own session")
    s, _, body = b.send(SITE, "/sso")
    check(s == 200 and f"n3xu5 — {a.handle}" in body, f"the hub greets {a.handle}")

    title = "deploy-check post"
    s, loc, _ = b.send(SITE, "/board/f/2", {"title": title, "body": "[b]hello[/b] from deploy-check"})
    check(s == 303 and (loc or "").startswith("/board/t/"), "a board thread is created")
    s, _, body = b.send(SITE, loc)
    check(s == 200 and "<strong>hello</strong>" in body, "and renders with BBCode")

    guest = Browser(a.local)
    s, _, body = guest.send(SITE, "/support", {"subject": "deploy-check", "body": "a test ticket", "contact": ""})
    m = re.search(r'href="(/support/t/[A-Za-z0-9_-]+)"', body)
    check(s == 200 and m and f"https://{SITE}/support/t/" in body, "a guest opens a support ticket")
    s, _, body = guest.send(SITE, m.group(1))
    check(s == 200 and "a test ticket" in body, "and its private link works")

    s, loc, _ = b.send(SITE, "/mail/logout")
    check(s == 303 and not b.jar[SITE].get("n3xu5_session"), "signing out of the site clears its session")
    print("deploy-check: all checks passed")


if __name__ == "__main__":
    main()

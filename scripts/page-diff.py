#!/usr/bin/env python3
"""Compare one page as served by the JS reference (:8787) and n3xu5d (:8080), byte for byte.

Both servers must be running in test mode from the same seed (`just ref-serve`, `just serve-test`),
and both are reset first so they start from the same state. A port of a page is faithful when this
prints `identical` for every role that can see it.

    scripts/page-diff.py /sso --as bob --as alice --as root
    scripts/page-diff.py /board --as bob --host n3xu5.art

Exit status: 0 when every compared page is identical, 1 otherwise. On a difference it shows the
first few places the two pages part, with context.
"""

import argparse
import sys
import urllib.request

REF = "http://127.0.0.1:8787"
RS = "http://127.0.0.1:8080"


def fetch(base, path, host, session):
    req = urllib.request.Request(base + path, headers={"Host": host})
    if session:
        req.add_header("Cookie", f"n3xu5_session={session}")

    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *a, **k):
            return None

    opener = urllib.request.build_opener(NoRedirect)
    try:
        with opener.open(req, timeout=20) as r:
            return r.status, r.headers.get("Location"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("Location"), e.read()


def reset(base):
    req = urllib.request.Request(base + "/__test/reset", method="POST")
    urllib.request.urlopen(req, timeout=20).read()


def first_differences(a, b, limit=3, context=60):
    out, i = [], 0
    n = min(len(a), len(b))
    while i < n and len(out) < limit:
        if a[i] != b[i]:
            out.append((i, a[max(0, i - context) : i + context], b[max(0, i - context) : i + context]))
            i += context * 2
        else:
            i += 1
    if not out and len(a) != len(b):
        out.append((n, a[n - context : n + context], b[n - context : n + context]))
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("path")
    p.add_argument("--as", dest="who", action="append", default=[], help="seed session to send (repeatable); none = signed out")
    p.add_argument("--host", default="n3xu5.art")
    args = p.parse_args()
    for base in (REF, RS):
        reset(base)
    ok = True
    for who in args.who or [None]:
        ra = fetch(REF, args.path, args.host, who)
        rb = fetch(RS, args.path, args.host, who)
        label = f"{args.path} as {who or 'signed-out'}"
        if ra == rb:
            print(f"{label}: identical ({ra[0]}, {len(ra[2])} bytes)")
            continue
        ok = False
        print(f"{label}: DIFFERENT")
        if ra[0] != rb[0] or ra[1] != rb[1]:
            print(f"  status/location: reference {ra[0]} {ra[1]!r}  vs  n3xu5d {rb[0]} {rb[1]!r}")
        if ra[2] != rb[2]:
            print(f"  body: reference {len(ra[2])} bytes, n3xu5d {len(rb[2])} bytes")
            for at, x, y in first_differences(ra[2], rb[2]):
                print(f"  @{at}\n    ref: {x!r}\n    rs:  {y!r}")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()

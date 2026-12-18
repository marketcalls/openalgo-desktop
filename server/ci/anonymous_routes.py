"""CI (server.yml): every signed-in route refuses a request with no session
(docs/server-build.md, W12 and the checklist).

The routes come from the reviewed route table itself: every
`r!(METHOD, "path", User | UserJson, handler)` in src-tauri/src/server/routes
(the public ones are the list pinned by `public_route_list_is_exactly_the_
reviewed_one` in server/tests.rs). Each is asked once, as JSON, with no
cookie; any 2xx answer is a failure. A route the server build leaves out
answers 404, which is a refusal too.

    python3 -I server/ci/anonymous_routes.py --base http://127.0.0.1:5000 \
        --host algo.example.com --routes src-tauri/src/server/routes
"""

import argparse
import pathlib
import re
import sys
import time
import urllib.error
import urllib.request

ROUTE = re.compile(r'r!\(\s*(GET|POST|PUT|PATCH|DELETE)\s*,\s*"([^"]+)"\s*,\s*(User|UserJson)\b', re.S)
PARAM = re.compile(r"\{\*?[a-z_0-9]+\}")
# Below this the parser has stopped finding the table: fail rather than pass.
MIN_ROUTES = 150


def signed_in_routes(root):
    found = set()
    for path in sorted(pathlib.Path(root).rglob("*.rs")):
        name = path.name
        if name == "tests.rs" or name.endswith("_tests.rs") or "tests" in path.parts[len(pathlib.Path(root).parts):-1]:
            continue
        for method, route, _ in ROUTE.findall(path.read_text(encoding="utf-8")):
            found.add((method, route))
    return sorted(found, key=lambda r: (r[1], r[0]))


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def status_of(opener, base, host, method, route):
    url = base + PARAM.sub("x1", route)
    data = b"{}" if method in ("POST", "PUT", "PATCH") else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Host", host)
    req.add_header("Accept", "application/json")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with opener.open(req, timeout=30) as resp:
            return resp.status
    except urllib.error.HTTPError as e:
        return e.code


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--host", required=True)
    ap.add_argument("--routes", required=True)
    args = ap.parse_args()
    routes = signed_in_routes(args.routes)
    if len(routes) < MIN_ROUTES:
        print(f"::error::Only {len(routes)} signed-in routes found in {args.routes}; the table's form changed.")
        return 1
    opener = urllib.request.build_opener(NoRedirect)
    served, counts = [], {}
    for method, route in routes:
        code = status_of(opener, args.base, args.host, method, route)
        counts[code] = counts.get(code, 0) + 1
        if 200 <= code < 300:
            served.append(f"{method} {route} -> {code}")
        time.sleep(0.02)
    print(f"{len(routes)} signed-in routes asked anonymously; answers: {dict(sorted(counts.items()))}")
    for line in served:
        print(f"::error::Served to an anonymous request: {line}")
    return 1 if served else 0


if __name__ == "__main__":
    sys.exit(main())

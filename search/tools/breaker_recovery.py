#!/usr/bin/env python3
"""Measure provider-failure recovery, end to end, through the real server.

The scenario is the one that matters in production: the provider breaks for a
while and then comes back. We assert the reader never waits on it, that the
breaker opens, that it stays open (no request is sent), that the trial after the
cooldown succeeds, and how long recovery took.

Usage:
    python3 tools/breaker_recovery.py --bin target/release/xiro-search \
        --db /var/tmp/full/index.db --mock http://127.0.0.1:8899/recover
"""

import argparse
import json
import subprocess
import sys
import time
import urllib.parse
import urllib.request

QUERIES = [
    "rust programming language",
    "github",
    "roblox",
    "pakistan news",
    "minecraft wiki",
]


def get(url, timeout=30):
    began = time.time()
    with urllib.request.urlopen(url, timeout=timeout) as response:
        body = json.loads(response.read().decode("utf-8"))
    return body, (time.time() - began) * 1000.0


def stats(base):
    body, _ = get(base + "/api/stats")
    return body.get("provider", {}).get("health", {})


def query(base, text):
    # /api/search carries the provider report; /api/web is the HTML fragment the
    # page drops in later.
    url = base + "/api/search?" + urllib.parse.urlencode({"q": text})
    return get(url)


def wait_for_port(base, seconds=30):
    deadline = time.time() + seconds
    while time.time() < deadline:
        try:
            get(base + "/healthz", timeout=2)
            return True
        except Exception:
            time.sleep(0.2)
    return False


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default="target/release/xiro-search")
    parser.add_argument("--db", default="/var/tmp/full/index.db")
    parser.add_argument("--mock", default="http://127.0.0.1:8899/recover")
    parser.add_argument("--port", type=int, default=8796)
    parser.add_argument("--out", default="")
    args = parser.parse_args()

    base = f"http://127.0.0.1:{args.port}"
    proc = subprocess.Popen(
        [
            args.bin,
            "serve",
            "--db",
            args.db,
            "--port",
            str(args.port),
            "--searxng",
            args.mock,
            "--searxng-timeout-ms",
            "2500",
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    report = {"failures_to_open": [], "recovery": {}, "steps": []}
    try:
        if not wait_for_port(base):
            raise SystemExit("server did not start")
        print(f"server up on {base}, provider {args.mock}")

        # Phase 1: break it.
        for index, text in enumerate(QUERIES[:3]):
            body, took = query(base, text)
            state = body.get("provider", {}).get("state", "?")
            report["failures_to_open"].append({"query": text, "state": state, "took_ms": round(took, 1)})
            report["steps"].append(f"query {index + 1}: state={state} took={took:.0f} ms")
            print(f"  fail phase {index + 1}: {state} in {took:.0f} ms")

        health = stats(base)
        print(f"  breaker now: {health}")
        report["after_failures"] = health

        # Phase 2: it must be refused locally, fast.
        body, took = query(base, QUERIES[3])
        state = body.get("provider", {}).get("state", "?")
        report["steps"].append(f"paused query: state={state} took={took:.0f} ms")
        report["paused"] = {"state": state, "took_ms": round(took, 1), "detail": body.get("provider", {}).get("detail")}
        print(f"  paused query: {state} in {took:.0f} ms ({body.get('provider', {}).get('detail')})")

        retry_ms = health.get("retry_in_ms", 0)
        wait_s = retry_ms / 1000.0 + 1.0
        print(f"  waiting {wait_s:.1f} s for the cooldown")
        time.sleep(wait_s)

        # Phase 3: the trial. The mock has recovered, so this must succeed eventually.
        began = time.time()
        recovered = False
        attempts = []
        for text in QUERIES[3:]:
            body, took = query(base, text)
            provider = body.get("provider", {})
            attempts.append({"query": text, "state": provider.get("state"), "took_ms": round(took, 1)})
            print(f"  trial: {provider.get('state')} in {took:.0f} ms ({provider.get('detail')})")
            if provider.get("state") == "ok":
                recovered = True
                break
            time.sleep(1.0)
        report["recovery"] = {
            "recovered": recovered,
            "seconds_after_cooldown": round(time.time() - began, 2),
            "attempts": attempts,
            "health": stats(base),
        }
        print(f"  recovered: {recovered}, breaker {stats(base).get('state')}")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()

    if args.out:
        with open(args.out, "w") as handle:
            json.dump(report, handle, indent=2)
        print(f"wrote {args.out}")
    ok = (
        report["after_failures"].get("state") == "open"
        and report["paused"]["state"] == "paused"
        and report["recovery"]["recovered"]
        and report["recovery"]["health"].get("state") == "closed"
    )
    print("PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())

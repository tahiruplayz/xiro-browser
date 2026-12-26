#!/usr/bin/env python3
"""Database-side latency and concurrency, without the Edge Function in the path.

Two numbers are worth separating when someone asks "is it fast?":

  * what the browser waits for (Edge Function + network + database), measured by
    bench_cloud.py, and
  * what the database itself costs, measured here by calling the same RPC that the
    function calls, directly over PostgREST.

The difference is the price of the edge layer. This script also runs a concurrent
load phase, which the API's rate limiter would otherwise mask — the limiter is
per instance and per IP, and it is not part of the database's behaviour.

Usage:
    set -a; . ~/.xiro-cloud.env; set +a
    python3 cloud/bench/bench_rpc.py --requests 200 --concurrency 8
"""

import argparse
import json
import os
import statistics
import threading
import time
import urllib.request
from collections import Counter


def load_queries(path, limit=0):
    out = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.rstrip("\n")
            if not line or line.startswith("#") or "\t" not in line:
                continue
            out.append(line.split("\t")[0].strip())
    return out[:limit] if limit else out


def rpc(base, anon, query, per_page=10, timeout=30):
    body = json.dumps({
        "q_raw": query,
        "page_no": 1,
        "per_page": per_page,
        "kind_filter": None,
    }).encode()
    request = urllib.request.Request(
        f"{base}/rest/v1/rpc/xiro_search",
        data=body,
        headers={
            "content-type": "application/json",
            "apikey": anon,
            "authorization": f"Bearer {anon}",
        },
        method="POST",
    )
    began = time.time()
    with urllib.request.urlopen(request, timeout=timeout) as response:
        rows = json.loads(response.read().decode("utf-8"))
    return rows, (time.time() - began) * 1000.0


def percentile(values, fraction):
    if not values:
        return 0.0
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(round(fraction * (len(ordered) - 1))))]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default=os.environ.get("XIRO_CLOUD_URL", ""))
    parser.add_argument("--anon", default=os.environ.get("XIRO_CLOUD_ANON_KEY", ""))
    parser.add_argument("--queries", default="search/eval/web_queries.tsv")
    parser.add_argument("--requests", type=int, default=200)
    parser.add_argument("--concurrency", type=int, default=8)
    parser.add_argument("--out", default="")
    args = parser.parse_args()

    queries = load_queries(args.queries)
    plan = [queries[i % len(queries)] for i in range(args.requests)]

    # Warm path: one connection setup is not the database's fault.
    rpc(args.base, args.anon, "warmup")

    latencies = []
    errors = Counter()
    lock = threading.Lock()

    def worker(chunk):
        for query in chunk:
            try:
                rows, ms = rpc(args.base, args.anon, query)
                with lock:
                    latencies.append(ms)
            except Exception as error:  # noqa: BLE001
                with lock:
                    errors[type(error).__name__] += 1

    began = time.time()
    size = max(1, len(plan) // args.concurrency + 1)
    threads = [
        threading.Thread(target=worker, args=(plan[i : i + size],))
        for i in range(0, len(plan), size)
    ]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    wall = time.time() - began

    summary = {
        "endpoint": f"{args.base}/rest/v1/rpc/xiro_search",
        "requests": len(plan),
        "concurrency": args.concurrency,
        "wall_s": round(wall, 2),
        "throughput_rps": round(len(plan) / wall, 2) if wall else 0,
        "ok": len(latencies),
        "errors": dict(errors),
        "p50_ms": round(percentile(latencies, 0.5), 1),
        "p95_ms": round(percentile(latencies, 0.95), 1),
        "max_ms": round(max(latencies), 1) if latencies else 0,
        "mean_ms": round(statistics.fmean(latencies), 1) if latencies else 0,
    }
    print(json.dumps(summary, indent=2))
    if args.out:
        with open(args.out, "w") as handle:
            json.dump(summary, handle, indent=2)
        print(f"wrote {args.out}")


if __name__ == "__main__":
    main()

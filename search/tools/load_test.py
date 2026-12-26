#!/usr/bin/env python3
"""Load and reliability test for a running XIRO Search instance.

Two questions, both required before calling any deployment "production ready":

  1. Does the service stay correct and fast under concurrent searches?
  2. Does the upstream provider keep answering, or does the search engine start
     refusing us part-way through (rate limits, CAPTCHAs, suspensions)?

Usage:
    python3 tools/load_test.py --base http://127.0.0.1:8793 \
        --queries eval/web_queries.tsv --requests 200 --concurrency 8 \
        --out /var/tmp/eval3/load.json
"""

import argparse
import json
import random
import statistics
import threading
import time
import urllib.parse
import urllib.request
from collections import Counter


def load_queries(path, limit=0):
    queries = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.rstrip("\n")
            if not line or line.startswith("#") or "\t" not in line:
                continue
            queries.append(line.split("\t")[0].strip())
    if limit:
        queries = queries[:limit]
    return queries


def one(base, query, timeout):
    began = time.time()
    url = base + "/api/search?" + urllib.parse.urlencode({"q": query})
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:
            body = json.loads(response.read().decode("utf-8"))
        elapsed = (time.time() - began) * 1000.0
        provider = body.get("provider") or {}
        web = body.get("web") or {}
        return {
            "ok": True,
            "ms": elapsed,
            "state": provider.get("state") or web.get("state") or "?",
            "local": len(body.get("results") or []),
            "web": len(web.get("results") or []) if isinstance(web, dict) else 0,
            "engines": (web.get("engines") or []) if isinstance(web, dict) else [],
            "took_ms": (web.get("took_ms") if isinstance(web, dict) else None),
        }
    except Exception as error:  # noqa: BLE001
        return {"ok": False, "ms": (time.time() - began) * 1000.0, "error": str(error)}


def percentile(values, fraction):
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, int(round(fraction * (len(ordered) - 1))))
    return ordered[index]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default="http://127.0.0.1:8793")
    parser.add_argument("--queries", default="eval/web_queries.tsv")
    parser.add_argument("--requests", type=int, default=120)
    parser.add_argument("--concurrency", type=int, default=6)
    parser.add_argument("--timeout", type=float, default=40.0)
    parser.add_argument("--out", default="")
    args = parser.parse_args()

    queries = load_queries(args.queries)
    if not queries:
        raise SystemExit("no queries")
    plan = [queries[i % len(queries)] for i in range(args.requests)]
    random.Random(7).shuffle(plan)

    results = []
    lock = threading.Lock()
    began = time.time()

    def worker(chunk):
        for text in chunk:
            outcome = one(args.base, text, args.timeout)
            outcome["query"] = text
            with lock:
                results.append(outcome)

    threads = []
    size = max(1, len(plan) // args.concurrency + 1)
    for index in range(0, len(plan), size):
        thread = threading.Thread(target=worker, args=(plan[index : index + size],))
        thread.start()
        threads.append(thread)
    for thread in threads:
        thread.join()
    wall = time.time() - began

    latencies = [r["ms"] for r in results if r.get("ok")]
    states = Counter(r.get("state", "?") for r in results)
    engines = Counter()
    for r in results:
        for engine in r.get("engines") or []:
            engines[engine] += 1
    errors = Counter(r.get("error", "") for r in results if not r.get("ok"))

    summary = {
        "base": args.base,
        "requests": len(results),
        "concurrency": args.concurrency,
        "wall_s": round(wall, 2),
        "throughput_rps": round(len(results) / wall, 2) if wall else 0,
        "http_errors": sum(1 for r in results if not r.get("ok")),
        "error_kinds": dict(errors),
        "p50_ms": round(percentile(latencies, 0.50), 1),
        "p95_ms": round(percentile(latencies, 0.95), 1),
        "max_ms": round(max(latencies), 1) if latencies else 0,
        "mean_ms": round(statistics.fmean(latencies), 1) if latencies else 0,
        "provider_states": dict(states),
        "engines_seen": dict(engines.most_common()),
        "local_results_mean": round(statistics.fmean([r["local"] for r in results]), 2),
        "web_results_mean": round(statistics.fmean([r["web"] for r in results]), 2),
    }
    print(json.dumps(summary, indent=2))
    if args.out:
        with open(args.out, "w") as handle:
            json.dump({"summary": summary, "results": results}, handle, indent=2)
        print(f"wrote {args.out}")


if __name__ == "__main__":
    main()

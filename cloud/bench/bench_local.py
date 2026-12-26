#!/usr/bin/env python3
"""Measure the *local* engine with the same harness the cloud is measured with.

The local numbers in docs/XIRO_CLOUD_BENCH.md come from `xiro-search eval`, a Rust
binary. Comparing them with a Python harness is a comparison of two programs, not
of two engines. This script removes that difference: it calls the local engine's
HTTP API (127.0.0.1:8720/api/search), reads the result list in rank order, and
scores it with the same label parser and matcher as bench_sql.py — which are
themselves copied from search/src/eval.rs.

    /var/tmp/target/release/xiro-search serve --db /var/tmp/full/index.db --port 8720
    python3 cloud/bench/bench_local.py --out /var/tmp/cloud/local_http.json
"""

import argparse
import json
import os
import sys
import time
import urllib.parse
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, "cloud", "bench"))

from bench_cloud import load_queries, matches  # noqa: E402


def call(base, query, per_page=10, timeout=30):
    url = f"{base}/api/search?" + urllib.parse.urlencode({"q": query, "per_page": per_page,
                                                          "web": "0"})
    started = time.perf_counter()
    with urllib.request.urlopen(url, timeout=timeout) as response:
        payload = json.loads(response.read().decode("utf-8"))
    return payload, (time.perf_counter() - started) * 1000.0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--queries", default=os.path.join(ROOT, "search/eval/web_queries.tsv"))
    parser.add_argument("--base", default="http://127.0.0.1:8720")
    parser.add_argument("--out", required=True)
    args = parser.parse_args()

    cases = load_queries(args.queries)
    hits = {1: 0, 3: 0, 5: 0, 10: 0}
    reciprocal = 0.0
    zero = 0
    latencies = []
    per_category = {}
    detail = []
    for case in cases:
        payload, elapsed = call(args.base, case["query"])
        latencies.append(elapsed)
        urls = [row.get("url", "") for row in payload.get("results", [])][:10]
        if not urls:
            zero += 1
        rank = None
        for position, url in enumerate(urls[:10], start=1):
            if matches(case["expected"], url):
                rank = position
                break
        for cutoff in hits:
            if rank is not None and rank <= cutoff:
                hits[cutoff] += 1
        if rank is not None:
            reciprocal += 1.0 / rank
        bucket = per_category.setdefault(case["category"],
                                         {"n": 0, "h1": 0, "h5": 0, "h10": 0, "zero": 0})
        bucket["n"] += 1
        if not urls:
            bucket["zero"] += 1
        if rank is not None:
            bucket["h10"] += 1
            if rank <= 5:
                bucket["h5"] += 1
            if rank == 1:
                bucket["h1"] += 1
        detail.append({"query": case["query"], "category": case["category"], "rank": rank,
                       "top": urls[:10], "expected": case["expected"],
                       "corrected": payload.get("corrected"), "intent": payload.get("intent")})

    total = len(cases)
    latencies.sort()
    result = {
        "fn": "local-http",
        "queries": total,
        "hit@1": round(hits[1] / total, 3),
        "hit@3": round(hits[3] / total, 3),
        "hit@5": round(hits[5] / total, 3),
        "hit@10": round(hits[10] / total, 3),
        "mrr": round(reciprocal / total, 3),
        "zero": zero,
        "p50_ms": round(latencies[len(latencies) // 2], 1),
        "p95_ms": round(latencies[int(len(latencies) * 0.95)], 1),
        "per_category": {
            k: {kk: (round(vv / v["n"], 3) if kk in ("h1", "h5", "h10", "zero") else vv)
                for kk, vv in v.items()}
            for k, v in sorted(per_category.items())
        },
        "detail": detail,
    }
    with open(args.out, "w", encoding="utf-8") as handle:
        json.dump(result, handle, indent=1)
    print(json.dumps({k: v for k, v in result.items() if k not in ("detail", "per_category")},
                     indent=1))


if __name__ == "__main__":
    main()

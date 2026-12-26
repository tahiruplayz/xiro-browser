#!/usr/bin/env python3
"""Measure which engine owns the result block, before and after XIRO's mixing.

The question this answers: with several engines enabled, does one of them supply
most of the rows — and if so, does XIRO's `diversify` round-robin actually change
that, or just shuffle noise?

It queries a live SearXNG instance directly (no bang, all enabled engines), so
`engines` on each result is what the instance merged, then re-applies XIRO's
round-robin locally to the same rows.

Usage:
    python3 tools/engine_share.py --base http://127.0.0.1:8901 \
        --queries eval/web_queries.tsv --limit 80 --out /var/tmp/eval3/share.json
"""

import argparse
import json
import urllib.parse
import urllib.request
from collections import Counter

CAP = 0.6  # the same 60 % share cap XIRO applies


def load_queries(path, limit):
    out = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.rstrip("\n")
            if not line or line.startswith("#") or "\t" not in line:
                continue
            out.append(line.split("\t")[0].strip())
    return out[:limit] if limit else out


def primary(result):
    engines = result.get("engines") or []
    return engines[0] if engines else (result.get("engine") or "?")


def diversify(items):
    """Python twin of hybrid::diversify — keep the two in step."""
    buckets = []
    for item in items:
        key = primary(item).lower()
        for name, bucket in buckets:
            if name == key:
                bucket.append(item)
                break
        else:
            buckets.append((key, [item]))
    if len(buckets) <= 1:
        return [item for _, bucket in buckets for item in bucket]
    total = sum(len(bucket) for _, bucket in buckets)
    cap = max(1, min(total, int(-(-total * CAP // 1))))
    taken = [0] * len(buckets)
    cursors = [0] * len(buckets)
    out = []
    while len(out) < total:
        progressed = False
        for index, (_, bucket) in enumerate(buckets):
            if len(out) >= total:
                break
            if cursors[index] >= len(bucket) or taken[index] >= cap:
                continue
            out.append(bucket[cursors[index]])
            cursors[index] += 1
            taken[index] += 1
            progressed = True
        if not progressed:
            for index, (_, bucket) in enumerate(buckets):
                out.extend(bucket[cursors[index] :])
            break
    return out


def shares(items, top):
    counted = Counter(primary(item) for item in items[:top])
    total = sum(counted.values()) or 1
    return {engine: round(count / total, 3) for engine, count in counted.most_common()}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default="http://127.0.0.1:8901")
    parser.add_argument("--queries", default="eval/web_queries.tsv")
    parser.add_argument("--limit", type=int, default=80)
    parser.add_argument("--out", default="")
    args = parser.parse_args()

    queries = load_queries(args.queries, args.limit)
    rows = []
    before_top10 = Counter()
    after_top10 = Counter()
    dominated_before = 0
    dominated_after = 0
    single_engine_before = 0
    single_engine_after = 0

    for query in queries:
        url = args.base + "/search?" + urllib.parse.urlencode(
            {"q": query, "format": "json", "safesearch": "0"}
        )
        try:
            with urllib.request.urlopen(url, timeout=30) as response:
                body = json.loads(response.read().decode("utf-8"))
        except Exception as error:  # noqa: BLE001
            rows.append({"query": query, "error": str(error)})
            continue
        results = body.get("results") or []
        mixed = diversify(results)
        before = shares(results, 10)
        after = shares(mixed, 10)
        for engine, share in before.items():
            before_top10[engine] += share
        for engine, share in after.items():
            after_top10[engine] += share
        dominated_before += int(bool(before) and max(before.values()) > 0.6)
        dominated_after += int(bool(after) and max(after.values()) > 0.6)
        single_engine_before += int(len(before) == 1)
        single_engine_after += int(len(after) == 1)
        rows.append(
            {
                "query": query,
                "results": len(results),
                "before_top10": before,
                "after_top10": after,
                "first_three_before": [primary(r) for r in results[:3]],
                "first_three_after": [primary(r) for r in mixed[:3]],
            }
        )

    ok = [r for r in rows if "error" not in r]
    summary = {
        "queries": len(rows),
        "answered": len(ok),
        "mean_results": round(sum(r["results"] for r in ok) / len(ok), 2) if ok else 0,
        "queries_dominated_before": dominated_before,
        "queries_dominated_after": dominated_after,
        "queries_single_engine_before": single_engine_before,
        "queries_single_engine_after": single_engine_after,
        "mean_share_top10_before": {
            engine: round(total / len(ok), 3) for engine, total in before_top10.most_common()
        },
        "mean_share_top10_after": {
            engine: round(total / len(ok), 3) for engine, total in after_top10.most_common()
        },
    }
    print(json.dumps(summary, indent=2))
    if args.out:
        with open(args.out, "w") as handle:
            json.dump({"summary": summary, "per_query": rows}, handle, indent=2)
        print(f"wrote {args.out}")


if __name__ == "__main__":
    main()

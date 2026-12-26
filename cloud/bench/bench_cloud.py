#!/usr/bin/env python3
"""Benchmark the cloud search API against the local index, query for query.

Three questions, in order:

  1. How fast is the public API, end to end, from a client that is not in the
     database's region? (That is the number a browser feels.)
  2. Does ranking survive the migration? Computed as agreement with the local
     build: same top hit, overlap@10, and the cases each one wins.
  3. What happens under concurrency, and does the rate limiter hold?

Credentials come from the environment, never from the file:
    set -a; . ~/.xiro-cloud.env; set +a
    python3 cloud/bench/bench_cloud.py --queries search/eval/web_queries.tsv \
        --local /var/tmp/eval3/local.json --out /var/tmp/cloud/bench.json
"""

import argparse
import json
import os
import statistics
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import Counter

# Queries the API's rate limiter rejected once; reported in the summary.
RATE_LIMITED: list[str] = []


def load_queries(path):
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.rstrip("\n")
            if not line or line.startswith("#") or "\t" not in line:
                continue
            parts = line.split("\t")
            # The label column holds alternatives separated by spaces, not commas —
            # that is how search/src/eval.rs parses it, and the local baseline was
            # measured with that parser. Splitting on "," here silently kept
            # space-separated pairs ("a/ b/") as one unmatchable string, which
            # under-counted every cloud hit for queries carrying two alternatives.
            expected = [p.strip() for p in parts[1].split() if p.strip()]
            category = parts[2].strip() if len(parts) > 2 else "uncategorised"
            rows.append({"query": parts[0].strip(), "expected": expected, "category": category})
    return rows


def without_www(url):
    """The reference evaluator's www rule, copied exactly.

    search/src/eval.rs::without_www() strips "://www." from both the expectation
    and the candidate before comparing. The local baseline was measured with that
    rule, so anything measured here has to use it too — otherwise a correct result
    on www.<site> is scored as a miss and the cloud looks worse than it is.
    """
    return url.replace("://www.", "://")


def normalise(url):
    url = url.split("#")[0].rstrip("/")
    return url[4:] if url.startswith("www.") else url.replace("://www.", "://")


def matches(expected, url):
    url = without_www(url).replace("http://", "").replace("https://", "")
    for want in expected:
        want = without_www(want).replace("http://", "").replace("https://", "").rstrip("/")
        if url == want or url.startswith(want):
            return True
    return False


def call(base, anon, query, per_page=10, web=False, timeout=30):
    params = {"q": query, "per_page": str(per_page)}
    if not web:
        params["web"] = "0"
    url = f"{base}/functions/v1/xiro-search?{urllib.parse.urlencode(params)}"
    request = urllib.request.Request(
        url,
        headers={
            "apikey": anon,
            "authorization": f"Bearer {anon}",
            "accept": "application/json",
        },
    )
    began = time.time()
    with urllib.request.urlopen(request, timeout=timeout) as response:
        payload = json.loads(response.read().decode("utf-8"))
        headers = dict(response.headers)
    return payload, (time.time() - began) * 1000.0, headers


def call_with_retry(base, anon, query, per_page=10, web=False, timeout=30, attempts=6):
    """The API has a rate limiter; a benchmark is not exempt from it.

    Retrying on 429 with the server's own backoff is also the honest way to
    measure it: the run reports how often the limiter fired.
    """
    delay = 1.0
    for attempt in range(attempts):
        try:
            return call(base, anon, query, per_page=per_page, web=web, timeout=timeout)
        except urllib.error.HTTPError as error:
            if error.code != 429 or attempt == attempts - 1:
                raise
            RATE_LIMITED.append(query)
            time.sleep(delay)
            delay = min(delay * 1.6, 8.0)
    raise RuntimeError("unreachable")


def percentile(values, fraction):
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, int(round(fraction * (len(ordered) - 1))))
    return ordered[index]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--queries", default="search/eval/web_queries.tsv")
    parser.add_argument("--base", default=os.environ.get("XIRO_CLOUD_URL", ""))
    parser.add_argument("--anon", default=os.environ.get("XIRO_CLOUD_ANON_KEY", ""))
    parser.add_argument("--local", default="", help="local eval JSON to compare against")
    parser.add_argument("--pace", type=float, default=0.15, help="seconds between requests")
    parser.add_argument("--concurrency", type=int, default=0, help="also run a load phase")
    parser.add_argument("--load-requests", type=int, default=120)
    parser.add_argument("--with-web", action="store_true", help="include the provider block")
    parser.add_argument("--out", default="")
    args = parser.parse_args()

    if not args.base or not args.anon:
        print("set XIRO_CLOUD_URL and XIRO_CLOUD_ANON_KEY (see .xiro-cloud.env)", file=sys.stderr)
        return 2

    cases = load_queries(args.queries)
    print(f"{len(cases)} queries via {args.base}")

    # Warm-up: the first invocation pays a cold start that has nothing to do with
    # the query, so it is measured separately and excluded from the percentiles.
    warm_payload, warm_ms, warm_headers = call(args.base, args.anon, "warmup", web=args.with_web)
    print(f"cold start      {warm_ms:7.1f} ms  ({len(warm_payload.get('results', []))} rows)")

    latencies = []
    hit1 = hit3 = hit5 = hit10 = mrr = 0.0
    zero = 0
    per_category = {}
    details = []
    tops = {}

    for index, case in enumerate(cases, 1):
        try:
            payload, ms, _headers = call_with_retry(
                args.base, args.anon, case["query"], web=args.with_web
            )
        except urllib.error.HTTPError as error:
            print(f"  HTTP {error.code} on {case['query']!r}: {error.read()[:200]!r}")
            details.append({**case, "error": error.code})
            continue
        except Exception as error:  # noqa: BLE001
            print(f"  error on {case['query']!r}: {error}")
            details.append({**case, "error": str(error)})
            continue

        latencies.append(ms)
        results = payload.get("results") or []
        urls = [row.get("url") or "" for row in results]
        tops[case["query"]] = urls
        if not urls and not (payload.get("web") or {}).get("results"):
            zero += 1

        rank = None
        for position, url in enumerate(urls, 1):
            if matches(case["expected"], url):
                rank = position
                break
        if rank == 1:
            hit1 += 1
        if rank is not None and rank <= 3:
            hit3 += 1
        if rank is not None and rank <= 5:
            hit5 += 1
        if rank is not None and rank <= 10:
            hit10 += 1
            mrr += 1.0 / rank

        bucket = per_category.setdefault(
            case["category"], {"cases": 0, "hit1": 0, "hit10": 0, "zero": 0, "mrr": 0.0}
        )
        bucket["cases"] += 1
        bucket["zero"] += int(not urls)
        bucket["hit1"] += int(rank == 1)
        bucket["hit10"] += int(rank is not None and rank <= 10)
        bucket["mrr"] += 1.0 / rank if rank else 0.0
        details.append({**case, "rank": rank, "ms": round(ms, 2), "top": urls[:10]})

        if index % 25 == 0:
            print(f"  {index}/{len(cases)}  p50 {percentile(latencies, 0.5):.0f} ms")
        if args.pace:
            time.sleep(args.pace)

    n = len(cases) or 1
    summary = {
        "api": args.base,
        "queries": len(cases),
        "answered": len(latencies),
        "cold_start_ms": round(warm_ms, 1),
        "hit@1": round(hit1 / n, 3),
        "hit@3": round(hit3 / n, 3),
        "hit@5": round(hit5 / n, 3),
        "hit@10": round(hit10 / n, 3),
        "mrr@10": round(mrr / n, 3),
        "zero_result": zero,
        "p50_ms": round(percentile(latencies, 0.5), 1),
        "p95_ms": round(percentile(latencies, 0.95), 1),
        "max_ms": round(max(latencies), 1) if latencies else 0,
        "mean_ms": round(statistics.fmean(latencies), 1) if latencies else 0,
        "with_web_block": args.with_web,
        "rate_limited_retries": len(RATE_LIMITED),
        "categories": {
            name: {
                "cases": b["cases"],
                "hit@1": round(b["hit1"] / b["cases"], 3),
                "hit@10": round(b["hit10"] / b["cases"], 3),
                "mrr@10": round(b["mrr"] / b["cases"], 3),
                "zero": b["zero"],
            }
            for name, b in sorted(per_category.items())
        },
    }

    # ---- parity against the local build -----------------------------------
    if args.local and os.path.exists(args.local):
        with open(args.local) as handle:
            local = json.load(handle)
        # Two shapes are accepted: the Rust eval's ("details"/"found_at") and this
        # suite's own bench_local.py ("detail"/"rank"). Both are the same engine.
        local_detail = local.get("details") or local.get("detail") or []
        local_tops = {row["query"]: (row.get("top") or []) for row in local_detail}
        same_top1 = 0
        overlap = []
        local_only = 0
        cloud_only = 0
        compared = 0
        for detail in details:
            if "rank" not in detail or detail["query"] not in local_tops:
                continue
            compared += 1
            cloud_top = detail["top"]
            local_top = local_tops[detail["query"]]
            if cloud_top[:1] == local_top[:1]:
                same_top1 += 1
            if cloud_top and local_top:
                overlap.append(len(set(cloud_top) & set(local_top)) / len(set(cloud_top) | set(local_top)))
        local_rank_by_query = {}
        for row in local_detail:
            # Rust eval reports a 0-based index in "found_at"; bench_local reports a
            # 1-based "rank". Normalise both to 1-based (None = no hit in top 10).
            if "found_at" in row:
                index = row["found_at"]
                local_rank_by_query[row["query"]] = None if index is None else index + 1
            else:
                local_rank_by_query[row["query"]] = row.get("rank")
        for case in cases:
            local_rank = local_rank_by_query.get(case["query"])
            cloud_rank = next(
                (d.get("rank") for d in details if d["query"] == case["query"]), None
            )
            local_hit = local_rank is not None and local_rank < 10
            cloud_hit = cloud_rank is not None and cloud_rank <= 10
            if local_hit and not cloud_hit:
                local_only += 1
            if cloud_hit and not local_hit:
                cloud_only += 1
        summary["parity"] = {
            "compared": compared,
            "same_top1": round(same_top1 / compared, 3) if compared else 0,
            "mean_jaccard_at_10": round(statistics.fmean(overlap), 3) if overlap else 0,
            "hit_at_10_local_only": local_only,
            "hit_at_10_cloud_only": cloud_only,
            "local_report": {
                "hit@1": round(local.get("hit_at_1", local.get("hit@1", 0)), 3),
                "hit@10": round(local.get("hit_at_10", local.get("hit@10", 0)), 3),
                "mrr@10": round(local.get("mrr_at_10", local.get("mrr", 0)), 3),
            },
        }

    # ---- concurrency / load phase -----------------------------------------
    if args.concurrency > 0:
        print(f"load phase: {args.load_requests} requests, {args.concurrency} at a time")
        plan = [cases[i % len(cases)]["query"] for i in range(args.load_requests)]
        results = []
        statuses = Counter()
        lock = threading.Lock()

        def worker(chunk):
            for query in chunk:
                try:
                    payload, ms, _ = call_with_retry(args.base, args.anon, query, timeout=40)
                    state = payload.get("error", "ok")
                except urllib.error.HTTPError as error:
                    ms, state = 0.0, f"http_{error.code}"
                except Exception as error:  # noqa: BLE001
                    ms, state = 0.0, f"err_{type(error).__name__}"
                with lock:
                    results.append(ms)
                    statuses[state] += 1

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
        ok = [value for value in results if value > 0]
        summary["load"] = {
            "requests": len(results),
            "concurrency": args.concurrency,
            "wall_s": round(wall, 2),
            "throughput_rps": round(len(results) / wall, 2) if wall else 0,
            "p50_ms": round(percentile(ok, 0.5), 1),
            "p95_ms": round(percentile(ok, 0.95), 1),
            "max_ms": round(max(ok), 1) if ok else 0,
            "outcomes": dict(statuses),
        }

    print(json.dumps(summary, indent=2))
    if args.out:
        os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
        with open(args.out, "w") as handle:
            json.dump({"summary": summary, "details": details}, handle, indent=2)
        print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

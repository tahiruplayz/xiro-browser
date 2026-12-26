#!/usr/bin/env python3
"""Per-engine availability and usefulness study for the XIRO web provider.

SearXNG is a metasearch proxy: "the instance answered" says nothing about which
upstream engines did. This tool asks a live instance one engine at a time (via
its bang syntax), records what came back, how long it took, what the engine said
when it refused, and whether the answer was actually useful against a labelled
query set.

    python3 tools/engine_probe.py \
        --base http://127.0.0.1:8901 \
        --queries eval/web_queries.tsv \
        --engines google,bing,duckduckgo,brave,qwant,yandex,yahoo,seznam,naver,mwmbl \
        --limit 60 --concurrency 4 --delay 0.3 \
        --out /var/tmp/eval/engines.json

Output (JSON):
  engines[<name>] = {attempts, ok, empty, errors{msg: n}, availability,
                     useful_at_1/5/10, p50_ms, p95_ms, mean_results,
                     urls, unique_urls, contribution}
  queries[] = per query per engine outcome, kept so diversity can be recomputed
"""

import argparse
import json
import random
import statistics
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor

UA = "XIRO-Search-Engine-Study/1.0 (+https://github.com/tahiruplayz/xiro-browser)"


def load_queries(path, limit, per_category):
    rows, seen = [], set()
    by_cat = {}
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) < 3:
                continue
            query, expected, category = parts[0].strip(), parts[1].split(), parts[2].strip()
            if query.lower() in seen:
                continue
            seen.add(query.lower())
            rows.append({"query": query, "expected": expected, "category": category})
    if per_category:
        buckets = {}
        for row in rows:
            buckets.setdefault(row["category"], []).append(row)
        out = []
        for category, items in buckets.items():
            out.extend(items[:per_category])
        rows = out
    if limit:
        rows = rows[:limit]
    return rows


def matches(expected, url):
    strip = lambda u: u.replace("://www.", "://")
    url = strip(url)
    return any(url == strip(e) or url.startswith(strip(e)) for e in expected)


def ask(base, engine_shortcut, query, timeout):
    """One engine, one query. Returns (latency_ms, urls, engines_seen, error)."""
    url = "%s/search?%s" % (
        base.rstrip("/"),
        urllib.parse.urlencode({"q": "%s !%s" % (query, engine_shortcut), "format": "json"}),
    )
    request = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": "application/json"})
    started = time.time()
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            body = response.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        return (time.time() - started) * 1000, [], [], "HTTP %s" % error.code
    except Exception as error:  # timeouts, resets, DNS
        name = type(error).__name__
        return (time.time() - started) * 1000, [], [], "transport: %s" % name
    latency = (time.time() - started) * 1000
    try:
        payload = json.loads(body)
    except json.JSONDecodeError:
        return latency, [], [], "not JSON"
    urls = [r.get("url", "") for r in payload.get("results", []) if r.get("url")]
    seen = sorted({e for r in payload.get("results", []) for e in (r.get("engines") or [])})
    error = None
    for entry in payload.get("unresponsive_engines", []) or []:
        if isinstance(entry, list) and len(entry) >= 2:
            error = "%s: %s" % (entry[0], entry[1])
    return latency, urls, seen, error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="http://127.0.0.1:8901")
    parser.add_argument("--queries", default="eval/web_queries.tsv")
    parser.add_argument("--engines", required=True, help="comma-separated shortcuts")
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--per-category", type=int, default=0)
    parser.add_argument("--concurrency", type=int, default=4)
    parser.add_argument("--delay", type=float, default=0.3)
    parser.add_argument("--timeout", type=float, default=20.0)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()

    # Engine names come from the instance itself, so a shortcut can never be
    # silently attributed to the wrong engine.
    config = json.loads(
        urllib.request.urlopen(
            urllib.request.Request(args.base + "/config", headers={"User-Agent": UA}), timeout=30
        ).read()
    )
    by_shortcut = {
        e["shortcut"]: e["name"] for e in config.get("engines", []) if e.get("shortcut")
    }
    shortcuts = [s.strip() for s in args.engines.split(",") if s.strip()]
    unknown = [s for s in shortcuts if s not in by_shortcut]
    if unknown:
        raise SystemExit("unknown shortcuts for this instance: %s" % unknown)
    names = {s: by_shortcut[s] for s in shortcuts}

    queries = load_queries(args.queries, args.limit, args.per_category)
    print("queries: %d, engines: %d" % (len(queries), len(shortcuts)))

    records = []
    lock = threading.Lock()
    done = [0]

    def work(item):
        query, shortcut = item
        latency, urls, seen, error = ask(args.base, shortcut, query["query"], args.timeout)
        # A bang that did not take effect would mix engines together; report it
        # instead of crediting the wrong one.
        foreign = [e for e in seen if e and e != names[shortcut]]
        record = {
            "query": query["query"],
            "category": query["category"],
            "expected": query["expected"],
            "engine": names[shortcut],
            "shortcut": shortcut,
            "latency_ms": round(latency, 1),
            "urls": urls,
            "error": error,
            "foreign_engines": foreign,
            "hit": next((i for i, u in enumerate(urls) if matches(query["expected"], u)), None),
        }
        with lock:
            records.append(record)
            done[0] += 1
            if done[0] % 100 == 0:
                print("  %d done" % done[0], flush=True)
        time.sleep(args.delay + random.random() * args.delay)

    items = [(q, s) for s in shortcuts for q in queries]
    random.shuffle(items)  # spread load across engines instead of hammering one
    with ThreadPoolExecutor(max_workers=args.concurrency) as pool:
        list(pool.map(work, items))

    # --- aggregate ---------------------------------------------------------
    summary = {}
    for shortcut in shortcuts:
        name = names[shortcut]
        rows = [r for r in records if r["engine"] == name]
        errors = {}
        for r in rows:
            if r["error"]:
                errors[r["error"]] = errors.get(r["error"], 0) + 1
        with_results = [r for r in rows if r["urls"]]
        latencies = sorted(r["latency_ms"] for r in rows)
        percentile = lambda p: (
            round(latencies[min(len(latencies) - 1, int(round((len(latencies) - 1) * p)))], 1)
            if latencies
            else 0.0
        )
        hits = [r["hit"] for r in rows]
        useful = lambda n: sum(1 for h in hits if h is not None and h < n) / max(1, len(rows))
        summary[name] = {
            "shortcut": shortcut,
            "attempts": len(rows),
            "ok": len(with_results),
            "empty": len(rows) - len(with_results) - sum(1 for r in rows if r["error"]),
            "errors": errors,
            "availability": round(len(with_results) / max(1, len(rows)), 3),
            "useful_at_1": round(useful(1), 3),
            "useful_at_5": round(useful(5), 3),
            "useful_at_10": round(useful(10), 3),
            "p50_ms": percentile(0.50),
            "p95_ms": percentile(0.95),
            "mean_results": round(statistics.fmean([len(r["urls"]) for r in rows]), 1) if rows else 0,
            "foreign_bang_mixes": sum(1 for r in rows if r["foreign_engines"]),
        }

    # --- diversity ---------------------------------------------------------
    by_query = {}
    for r in records:
        if not r["urls"]:
            continue
        by_query.setdefault(r["query"], set()).update(r["urls"])
    totals = {"union_urls": sum(len(v) for v in by_query.values()), "queries_with_any": len(by_query)}
    for shortcut in shortcuts:
        name = names[shortcut]
        urls = {u for r in records if r["engine"] == name for u in r["urls"]}
        unique = 0
        for query, union in by_query.items():
            mine = {u for r in records if r["engine"] == name and r["query"] == query for u in r["urls"]}
            if mine and mine == union:
                unique += 1  # only this engine answered this query at all
        summary[name]["urls"] = len(urls)
        summary[name]["sole_answer_queries"] = unique
        summary[name]["contribution"] = round(
            unique / max(1, len(by_query)), 3
        )

    output = {
        "base": args.base,
        "queries": len(queries),
        "engines": summary,
        "totals": totals,
        "records": records,
    }
    with open(args.out, "w") as handle:
        json.dump(output, handle, indent=1)

    print("\n%-18s%8s%8s%8s%9s%9s%9s%8s" % ("engine", "attempts", "ok", "avail", "useful@1", "useful@5", "p50 ms", "p95 ms"))
    for name, row in sorted(summary.items(), key=lambda kv: -kv[1]["availability"]):
        print("%-18s%8d%8d%8.2f%9.2f%9.2f%9.1f%8.1f" % (
            name, row["attempts"], row["ok"], row["availability"],
            row["useful_at_1"], row["useful_at_5"], row["p50_ms"], row["p95_ms"]))
    print("\nerrors:")
    for name, row in summary.items():
        if row["errors"]:
            print("  %-18s %s" % (name, row["errors"]))
    print("\nwrote", args.out)


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Score a SQL ranker directly against the 257-query set, without the browser.

Why this exists: iterating on ranking through the Edge Function costs ~380 ms
per query plus a deploy. The ranker is a SQL function, so it can be measured in
place — same queries, same labels, same metric code as bench_cloud.py — and the
API is only benchmarked once the numbers are worth deploying.

    set -a; . ~/.xiro-cloud.env; set +a
    python3 cloud/bench/bench_sql.py --fn xiro_rank --out /var/tmp/cloud/sql_rank.json
    python3 cloud/bench/bench_sql.py --fn xiro_rank_bm25 --out /var/tmp/cloud/sql_bm25.json

Ranks are taken in the order the function returns them, page by page, so a hit
counted at rank 3 is genuinely the third result — not a match found somewhere in
a 30-row dump and labelled hit@10.
"""

import argparse
import json
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, "cloud", "bench"))

from bench_cloud import load_queries, matches  # noqa: E402  (same labels, same matcher)


def sql_literal(text):
    return "'" + text.replace("'", "''") + "'"


def build_sql(fn, cases, pages, per_page, kind, offset=0, arity=5):
    """One statement per (query, page), sent sequentially in a single session.

    Deliberately not a UNION ALL: the planner materialises the whole union into
    one result set and, at 48 calls, that was enough to wedge the free-plan
    instance. Sequential statements each get their own small plan.
    """
    lines = ["set statement_timeout = '90s';"]
    for index, case in enumerate(cases, start=offset):
        kind_arg = "null" if not kind else sql_literal(kind)
        for page in range(1, pages + 1):
            tail = f"{page}, {per_page}, {kind_arg}" + (", true" if arity == 5 else "")
            lines.append(
                f"select {index} as qi, {page} as pg, url, round(score::numeric, 3) as score, "
                f"relaxed from {fn}({sql_literal(case['query'])}, {tail});"
            )
    return "\n".join(lines) + "\n"


def run_psql(sql, timeout=1800):
    env = dict(os.environ)
    env.setdefault("PGCONNECT_TIMEOUT", "30")
    cmd = [
        "psql",
        "-h", env["XIRO_PGHOST"],
        "-p", env.get("XIRO_PGPORT", "5432"),
        "-U", env["XIRO_PGUSER"],
        "-d", env.get("XIRO_PGDATABASE", "postgres"),
        "-q", "-At", "-F", "\t", "-v", "ON_ERROR_STOP=1",
        "-f", "-",
    ]
    started = time.time()
    out = subprocess.run(cmd, input=sql, capture_output=True, text=True, timeout=timeout, env=env)
    if out.returncode != 0:
        raise SystemExit(f"psql failed: {out.stderr[-2000:]}")
    return out.stdout, time.time() - started


def evaluate(fn, cases, rows):
    """rows: list of (qi, pg, url, score, relaxed) already in returned order."""
    by_query = {i: [] for i in range(len(cases))}
    for qi, pg, url, score, relaxed in rows:
        by_query[int(qi)].append(url)

    hits = {1: 0, 3: 0, 5: 0, 10: 0}
    reciprocal = 0.0
    zero = 0
    per_category = {}
    detail = []
    for index, case in enumerate(cases):
        urls = by_query[index][:50]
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
        bucket = per_category.setdefault(
            case["category"], {"n": 0, "h1": 0, "h5": 0, "h10": 0, "zero": 0}
        )
        bucket["n"] += 1
        if not urls:
            bucket["zero"] += 1
        if rank is not None:
            bucket["h10"] += 1
            if rank <= 5:
                bucket["h5"] += 1
            if rank == 1:
                bucket["h1"] += 1
        detail.append(
            {"query": case["query"], "category": case["category"], "rank": rank,
             "top": urls[:10], "expected": case["expected"]}
        )

    total = len(cases)
    return {
        "fn": fn,
        "queries": total,
        "hit@1": round(hits[1] / total, 3),
        "hit@3": round(hits[3] / total, 3),
        "hit@5": round(hits[5] / total, 3),
        "hit@10": round(hits[10] / total, 3),
        "mrr": round(reciprocal / total, 3),
        "zero": zero,
        "per_category": {
            k: {kk: (round(vv / v["n"], 3) if kk in ("h1", "h5", "h10", "zero") else vv)
                for kk, vv in v.items()}
            for k, v in sorted(per_category.items())
        },
        "detail": detail,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--queries", default=os.path.join(ROOT, "search/eval/web_queries.tsv"))
    parser.add_argument("--fn", default="xiro_rank_bm25")
    parser.add_argument("--pages", type=int, default=1)
    parser.add_argument("--per-page", type=int, default=10)
    parser.add_argument("--kind", default=None)
    parser.add_argument("--arity", type=int, default=5, help="5 = ranker (…, strict), 4 = entry point")
    parser.add_argument("--batch", type=int, default=16,
                        help="queries per psql session")
    parser.add_argument("--out", required=True)
    args = parser.parse_args()

    cases = load_queries(args.queries)

    # Batched: a single 771-call UNION trips the project's statement timeout,
    # which would be a benchmark artefact rather than a ranking result.
    rows = []
    elapsed = 0.0
    batch = args.batch
    for start in range(0, len(cases), batch):
        chunk = cases[start:start + batch]
        sql = build_sql(args.fn, chunk, args.pages, args.per_page, args.kind,
                        offset=start, arity=args.arity)
        stdout, took = run_psql(sql)
        elapsed += took
        rows.extend(r for r in (line.split("\t") for line in stdout.splitlines() if line.strip())
                    if len(r) == 5)
        print(f"  {start + len(chunk)}/{len(cases)} queries", file=sys.stderr)
    result = evaluate(args.fn, cases, [r[:5] for r in rows])
    result["sql_seconds"] = round(elapsed, 2)
    result["ms_per_query"] = round(elapsed * 1000.0 / len(cases), 1)
    with open(args.out, "w", encoding="utf-8") as handle:
        json.dump(result, handle, indent=1)
    print(json.dumps({k: v for k, v in result.items() if k not in ("detail", "per_category")},
                     indent=1))
    print("per-category hit@1 / hit@10 / zero-rate:")
    for name, bucket in result["per_category"].items():
        print(f"  {name:<16} {bucket['h1']:.2f} / {bucket['h10']:.2f} / {bucket['zero']:.2f}"
              f"  (n={bucket['n']})")


if __name__ == "__main__":
    main()

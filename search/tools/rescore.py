#!/usr/bin/env python3
"""Re-score a saved eval JSON with a strict @10 cut-off.

Runs recorded before 2026-12-26 counted a match at any rank as a hit@10, which
flattered the hybrid numbers (a row at rank 16 is not a top-ten hit). The eval
binary now stops at ten; this tool recomputes the old files from their saved
per-case `found_at` so every number in the report is on the same footing.

Usage:
    python3 tools/rescore.py --report /var/tmp/eval3/live.json \
        --queries eval/web_queries.tsv --label "live, 5 engines"
"""

import argparse
import json


def categories(path):
    """query -> category, from the labelled TSV."""
    out = {}
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            parts = line.split("\t")
            if len(parts) < 2:
                continue
            query = parts[0].strip()
            tag = parts[-1].strip() if not parts[-1].startswith("http") else ""
            out[query] = tag or "uncategorised"
    return out


def score(details, per_case_cut):
    n = len(details) or 1
    hit1 = hit3 = hit5 = hit10 = mrr = ndcg = 0.0
    for case in details:
        at = case.get("found_at")
        if at is None:
            continue
        rank = at + 1
        if rank == 1:
            hit1 += 1
        if rank <= 3:
            hit3 += 1
        if rank <= 5:
            hit5 += 1
        if rank <= per_case_cut:
            hit10 += 1
            mrr += 1.0 / rank
            ndcg += 1.0 / max(1.0, __import__("math").log2(rank))
    return {
        "cases": len(details),
        "hit@1": round(hit1 / n, 3),
        "hit@3": round(hit3 / n, 3),
        "hit@5": round(hit5 / n, 3),
        "hit@10": round(hit10 / n, 3),
        "mrr@10": round(mrr / n, 3),
        "ndcg@10": round(ndcg / n, 3),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--report", required=True)
    parser.add_argument("--queries", default="eval/web_queries.tsv")
    parser.add_argument("--cut", type=int, default=10)
    parser.add_argument("--label", default="")
    parser.add_argument("--json", default="")
    args = parser.parse_args()

    with open(args.report) as handle:
        data = json.load(handle)
    details = data.get("details", [])
    strict = score(details, args.cut)

    # The hybrid eval only guarantees 10 local slots plus the web block, so a
    # reported rank can exceed ten; that is what the strict cut is for.
    loose = {
        "hit@10_as_reported": round(data.get("hit_at_10", 0), 3),
        "mrr@10_as_reported": round(data.get("mrr_at_10", 0), 3),
    }
    deadline = categories(args.queries)
    by_category = {}
    for case in details:
        tag = deadline.get(case["query"], "uncategorised")
        by_category.setdefault(tag, []).append(case)
    table = {tag: score(cases, args.cut) for tag, cases in sorted(by_category.items())}

    out = {"label": args.label, "strict": strict, "as_reported": loose, "categories": table}
    print(json.dumps(out, indent=2))
    if args.json:
        with open(args.json, "w") as handle:
            json.dump(out, handle, indent=2)


if __name__ == "__main__":
    main()

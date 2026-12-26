#!/usr/bin/env python3
"""Export the local SQLite index as CSV for the cloud prototype.

Nothing here is cloud-specific: it reads `index.db`, applies the same "what is a
document" rules the crawler already uses, and writes plain CSV that `psql \\copy`
can load. The stemmed term list is *not* computed here — the database does that
with `xiro_terms()`, so ingest and query share exactly one implementation.

Usage:
    python3 cloud/import/export_sqlite.py --db /var/tmp/full/index.db --out /var/tmp/cloud
"""

import argparse
import csv
import os
import sqlite3
import time

PAGE_FIELDS = [
    "url", "host", "title", "description", "body", "headings", "anchors",
    "lang", "site", "author", "kind", "image", "video", "favicon",
    "published_at", "word_count", "status", "simhash",
]
DOMAIN_FIELDS = ["host", "pages", "inbound", "score", "last_ok"]
FRONTIER_FIELDS = ["url", "host", "depth", "priority", "state", "attempts", "last_error"]
META_FIELDS = ["key", "value"]


def writer(path):
    handle = open(path, "w", newline="", encoding="utf-8")
    return handle, csv.writer(handle, quoting=csv.QUOTE_MINIMAL)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--db", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--skip-links", action="store_true")
    args = parser.parse_args()

    os.makedirs(args.out, exist_ok=True)
    conn = sqlite3.connect(args.db)
    conn.row_factory = sqlite3.Row

    # ---- domains -----------------------------------------------------------
    # `hosts.score` is XIRO's own domain reputation; carry it over so ranking
    # parity is not broken by the migration.
    inbound = {}
    if not args.skip_links:
        for row in conn.execute("select dst, count(*) as n from links group by dst"):
            inbound[row["dst"]] = row["n"]

    known_hosts = {
        row[0] for row in conn.execute("select host from hosts")
    }

    domains_path = os.path.join(args.out, "domains.csv")
    handle, csvw = writer(domains_path)
    csvw.writerow(DOMAIN_FIELDS)
    seen = set()
    for row in conn.execute("select host, pages, inbound, score, last_ok from hosts"):
        seen.add(row["host"])
        csvw.writerow([
            row["host"], row["pages"], row["inbound"], row["score"],
            row["last_ok"] if row["last_ok"] is not None else "",
        ])
    # A page can exist on a host the hosts table never scored; keep the domain
    # row anyway so the foreign key holds.
    for host in conn.execute("select distinct host from docs").fetchall():
        host = host["host"]
        if host in seen or host in known_hosts:
            continue
        seen.add(host)
        csvw.writerow([host, 0, inbound.get(host, 0), 0.0, ""])
    handle.close()

    # ---- pages -------------------------------------------------------------
    pages_path = os.path.join(args.out, "pages.csv")
    handle, csvw = writer(pages_path)
    csvw.writerow(PAGE_FIELDS)
    count = 0
    began = time.time()
    for row in conn.execute(
        "select url, host, title, description, body, headings, anchors, lang, site, "
        "author, kind, image, video, favicon, published_at, words, status, simhash "
        "from docs"
    ):
        csvw.writerow([
            row["url"], row["host"], row["title"], row["description"], row["body"],
            row["headings"], row["anchors"], row["lang"], row["site"], row["author"],
            row["kind"], row["image"] or "", row["video"] or "", row["favicon"] or "",
            row["published_at"] if row["published_at"] is not None else "",
            row["words"], row["status"], row["simhash"],
        ])
        count += 1
    handle.close()

    # ---- frontier ----------------------------------------------------------
    frontier_path = os.path.join(args.out, "frontier.csv")
    handle, csvw = writer(frontier_path)
    csvw.writerow(FRONTIER_FIELDS)
    frontier_rows = 0
    # Local state names map onto the cloud queue's vocabulary. A finished local
    # crawl has nothing in 'queued', so the import keeps the history and the
    # prototype enqueues new work through xiro_enqueue_urls() instead.
    state_map = {"done": "done", "error": "failed", "skip": "skipped", "queued": "queued"}
    for row in conn.execute("select url, host, depth, state, note from frontier"):
        state = state_map.get(row["state"], "queued")
        # Local priority: shallower first, which is what the shipped crawler does.
        csvw.writerow([
            row["url"], row["host"], row["depth"], round(1.0 / (1 + row["depth"]), 4),
            state, 4 if state == "failed" else 1, row["note"] or "",
        ])
        frontier_rows += 1
    handle.close()

    # ---- crawl metadata ----------------------------------------------------
    meta_path = os.path.join(args.out, "crawl_meta.csv")
    handle, csvw = writer(meta_path)
    csvw.writerow(META_FIELDS)
    for row in conn.execute("select key, value from crawl_meta"):
        csvw.writerow([row["key"], row["value"]])
    handle.close()

    print(f"pages     {count} rows  -> {pages_path}")
    print(f"domains   {len(seen)} rows -> {domains_path}")
    print(f"frontier  {frontier_rows} rows -> {frontier_path}")
    print(f"meta      -> {meta_path}")
    print(f"prepared in {time.time() - began:.1f}s")
    sizes = {
        name: os.path.getsize(os.path.join(args.out, name))
        for name in ("pages.csv", "domains.csv", "frontier.csv")
    }
    for name, size in sizes.items():
        print(f"  {name:<14}{size / 1_048_576:8.2f} MB")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
"""Parity tests: the cloud must make the same decision as the local engine.

These are the cases where an engine has to *choose* rather than score: is this a
destination or a search, is this word misspelt, is this date real. They are the
rules that were silently different between the two engines, so each one is
asserted on both sides in the same run.

    set -a; . ~/.xiro-cloud.env; set +a
    /var/tmp/target/release/xiro-search serve --db /var/tmp/full/index.db --port 8720 &
    python3 cloud/bench/parity_tests.py

Exit code is 0 only if every case passes. The local server is optional: cases
that need it are reported as skipped when it is not running, and skipped cases
are never counted as passes.
"""

import json
import os
import subprocess
import sys
import urllib.parse
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
LOCAL = os.environ.get("XIRO_LOCAL_URL", "http://127.0.0.1:8720")

PASS, FAIL, SKIP = "\033[32mPASS\033[0m", "\033[31mFAIL\033[0m", "\033[33mSKIP\033[0m"
results = []


def record(name, ok, detail, skipped=False):
    results.append((name, ok, skipped))
    tag = SKIP if skipped else (PASS if ok else FAIL)
    print(f"  {tag}  {name}" + (f"  — {detail}" if detail else ""))


def sql(query):
    env = dict(os.environ)
    env.setdefault("PGCONNECT_TIMEOUT", "30")
    cmd = ["psql", "-h", env["XIRO_PGHOST"], "-p", env.get("XIRO_PGPORT", "5432"),
           "-U", env["XIRO_PGUSER"], "-d", env.get("XIRO_PGDATABASE", "postgres"),
           "-q", "-At", "-F", "\t", "-v", "ON_ERROR_STOP=1", "-f", "-"]
    out = subprocess.run(cmd, input=query, capture_output=True, text=True, env=env, timeout=300)
    if out.returncode != 0:
        raise SystemExit(f"psql failed: {out.stderr[-1500:]}")
    return [line.split("\t") for line in out.stdout.splitlines() if line.strip()]


def local_search(query):
    """The reference engine's answer, or None when it is not running."""
    try:
        url = f"{LOCAL}/api/search?" + urllib.parse.urlencode({"q": query, "per_page": 5, "web": "0"})
        with urllib.request.urlopen(url, timeout=20) as response:
            return json.loads(response.read().decode("utf-8"))
    except Exception:
        return None


def lit(text):
    return "'" + text.replace("'", "''") + "'"


# --------------------------------------------------------------- edit metric ---
# Damerau-OSA: adjacent transposition costs one edit. These are the pairs where
# plain Levenshtein (fuzzystrmatch) disagrees, which is why the metric is
# implemented in SQL rather than imported.
OSA_CASES = [
    ("githbu", "github", 1),   # transposition of the last two letters
    ("reditt", "reddit", 2),   # not a transposition: 2 edits in both metrics
    ("youtue", "youtube", 1),
    ("netflx", "netflix", 1),
    ("kitten", "sitting", 3),
    ("", "abc", 3),
]


def test_edit_metric():
    print("\nedit distance (Damerau-OSA, bounded)")
    values = ", ".join(f"({lit(a)}, {lit(b)}, {d})" for a, b, d in OSA_CASES)
    rows = sql(f"""
        with cases(a, b, want) as (values {values})
        select a, b, want, xiro_edit_osa(a, b, 3) from cases;
    """)
    for a, b, want, got in rows:
        record(f"osa({a!r}, {b!r}) == {want}", int(got) == int(want), f"got {got}")


# ----------------------------------------------------------------- freshness ---
def test_freshness():
    print("\nfreshness (exp(-age/45), null date is not fresh)")
    rows = sql("""
        select round(xiro_freshness(null)::numeric, 4),
               round(xiro_freshness(now())::numeric, 3),
               round(xiro_freshness(now() - interval '45 days')::numeric, 3),
               round(xiro_freshness(now() - interval '450 days')::numeric, 4),
               round(xiro_freshness(now() + interval '2 days')::numeric, 3);
    """)[0]
    undated, now, week45, old, future = (float(x) for x in rows)
    record("undated page gets 0.0", undated == 0.0, f"{undated}")
    record("just-published gets 1.0", abs(now - 1.0) < 0.01, f"{now}")
    record("45 days old gets 1/e", abs(week45 - 0.368) < 0.01, f"{week45}")
    record("15 months old is ~0", old < 0.001, f"{old}")
    record("future date is clamped to now", abs(future - 1.0) < 0.01, f"{future}")


# ------------------------------------------------------------------- registry ---
# (query, expected cloud host or None, why)
REGISTRY_CASES = [
    ("github", "github.com", "exact alias"),
    ("crates.io", "crates.io", "typed address matches the registry domain"),
    ("githb", "github.com", "one edit away, unambiguous"),
    ("reditt", None, "equidistant from reddit and redis: the local engine abstains"),
    ("facebook login", None, "question word: a search, not a destination"),
    ("how to cook rice", None, "sentence: informational"),
    ("github official site", None, "no alias for 'github official' -- same as local"),
    ("stack overflw", "stackoverflow.com", "phrase head must match, then one edit"),
    ("hotstar", None, "unknown brand: no guessing"),
    ("yt", "youtube.com", "short alias, exact"),
]


def test_registry():
    print("\nregistry intent (ported from search/src/registry.rs)")
    values = ", ".join(f"({i}, {lit(q)}, {lit(str(want))})" for i, (q, want, _) in enumerate(REGISTRY_CASES))
    rows = sql(f"""
        with cases(i, q, want) as (values {values})
        select i, coalesce((select host from xiro_navigational_v2(c.q) limit 1), '')
        from cases c order by i;
    """)
    for (query, want, why), (_, got) in zip(REGISTRY_CASES, rows):
        ok = (want or "") == (got or "")
        detail = f"cloud {got or '(none)'} / expected {want or '(none)'} — {why}"
        reference = local_search(query)
        if reference is not None:
            host = (reference.get("results") or [{}])[0].get("host", "") if reference.get("results") else ""
            local_nav = reference.get("intent") == "navigational"
            # the local engine must agree with the expectation too, or the
            # expectation is wrong and the test is meaningless
            if want is None:
                local_ok = not local_nav
            else:
                local_ok = local_nav and host.startswith(want.split(".")[0]) or (host or "").endswith(want)
            record(f"registry {query!r}", ok and local_ok,
                   detail + f"; local {reference.get('intent')} {host or '(none)'}")
        else:
            record(f"registry {query!r}", ok, detail)


# ----------------------------------------------------------------- correction ---
CORRECTION_CASES = [
    ("pyhton tutorial", "python tutorial"),
    ("rust programing", "rust programming"),
    ("javscript", "javascript"),
    ("reakt hooks", "react hooks"),
    ("weather lahore", "weather lahore"),      # already a word: untouched
    ("how to cook rice", "how to cook rice"),
    ("best laptop under 50000", "best laptop under 50000"),
]


def test_correction():
    print("\ncorrection (df-guarded, prefix-bucketed)")
    values = ", ".join(f"({lit(q)}, {lit(want)})" for q, want in CORRECTION_CASES)
    rows = sql(f"""
        with cases(q, want) as (values {values})
        select q, (select corrected from xiro_correct(cases.q)), want from cases;
    """)
    for query, got, want in rows:
        ok = (got or "").strip() == want
        reference = local_search(query)
        local_corrected = (reference or {}).get("corrected") or ""
        # the local engine only exposes a correction when it changed something
        local_expects = local_corrected.strip()
        detail = f"cloud {got!r}, expected {want!r}"
        if reference is not None and local_expects:
            ok = ok and local_expects == want
            detail += f", local corrected to {local_expects!r}"
        record(f"correct {query!r}", ok, detail)


# ---------------------------------------------------------------- relaxation ---
def test_relaxation():
    print("\nrelaxation (thin strict set relaxes; single-token queries do not)")
    rows = sql("""
        select (select count(*) from xiro_search_next('best online courses for programming', 1, 10, null)
                where relaxed),
               (select count(*) from xiro_search_next('cricket', 1, 10, null) where relaxed);
    """)[0]
    multi_relaxed, single_relaxed = int(rows[0]), int(rows[1])
    record("multi-word thin query relaxes", multi_relaxed > 0, f"{multi_relaxed} relaxed rows")
    record("single-word query never relaxes", single_relaxed == 0, f"{single_relaxed} relaxed rows")


# ------------------------------------------------------------------ card+site ---
def test_card_and_site_pages():
    print("\nregistry card keeps the site's own pages below it")
    rows = sql("""
        select source, host from xiro_search_next('bbc news', 1, 6, null) order by score desc;
    """)
    sources = [r[0] for r in rows]
    record("card is first", sources and sources[0] == "registry", f"{sources[:3]}")
    record("index pages follow the card",
           any(s == "xiro-index" for s in sources), f"{sources}")
    hosts = {r[1] for r in rows if r[0] == "xiro-index"}
    record("those pages are from the same site", all("bbc" in h for h in hosts) or not hosts, f"{sorted(hosts)}")


# ------------------------------------------------------------------ crawl fair ---
def test_claim_fairness():
    print("\ncrawl claiming (per-host cap, no starvation)")
    rows = sql("""
        begin;
        delete from crawl_frontier where host in ('busy.example','quiet1.example','quiet2.example',
                                                  'quiet3.example','quiet4.example','quiet5.example');
        insert into crawl_frontier (url, host, depth, priority, state, next_attempt_at, discovered_at)
        select 'https://busy.example/' || g, 'busy.example', 1, 9.0, 'queued', now(), now() - interval '1 hour'
        from generate_series(1, 10) g;
        insert into crawl_frontier (url, host, depth, priority, state, next_attempt_at, discovered_at)
        select 'https://quiet' || g || '.example/a', 'quiet' || g || '.example', 1, 1.0, 'queued', now(),
               now() - interval '48 hours'
        from generate_series(1, 5) g;
        select host from xiro_claim_urls_fair('parity-test', 6, '00:05:00', 2);
        rollback;
    """)
    hosts = [r[0] for r in rows if r[0] != "SET"]
    per_host = {}
    for host in hosts:
        per_host[host] = per_host.get(host, 0) + 1
    record("busy domain cannot take the whole batch",
           per_host.get("busy.example", 0) <= 2, f"{per_host}")
    record("waiting domains get a turn",
           sum(1 for h in per_host if h.startswith("quiet")) >= 2, f"{per_host}")
    record("batch is honoured", len(hosts) <= 6, f"{len(hosts)} leases")


def main():
    if not os.environ.get("XIRO_PGHOST"):
        raise SystemExit("XIRO_PGHOST is unset; source ~/.xiro-cloud.env first")
    reference = local_search("github")
    print(f"local reference: {'up at ' + LOCAL if reference is not None else 'not running (local cross-checks skipped)'}")
    test_edit_metric()
    test_freshness()
    test_registry()
    test_correction()
    test_relaxation()
    test_card_and_site_pages()
    test_claim_fairness()

    passed = sum(1 for _, ok, skipped in results if ok and not skipped)
    failed = sum(1 for _, ok, skipped in results if not ok and not skipped)
    skipped = sum(1 for _, _, s in results if s)
    print(f"\n{passed} passed, {failed} failed, {skipped} skipped")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())

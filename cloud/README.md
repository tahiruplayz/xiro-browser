# XIRO Cloud Search (prototype)

A Supabase-backed copy of XIRO Search: Postgres for the index, an Edge Function
for the read path, crawler workers that lease work from the database.

**Status: prototype, measured, not shipped.** The bundled local index and the
`xiro-search serve` daemon are untouched and remain the default. Nothing here
deletes them, and the migration is gated on the comparison in
`docs/XIRO_CLOUD_BENCH.md`.

| path | what it is |
|---|---|
| `migrations/` | schema, search functions, RLS, stemmer, navigational registry, typo correction, bm25 term tables, crawl fairness, perf notes — applied in filename order |
| `import/export_sqlite.py` | SQLite index → CSV |
| `import/0001_import.sql` | CSV → Postgres, stems and tsvector computed in SQL |
| `import/0002_sites.sql` | `search/data/sites.tsv` → `official_sites` |
| `functions/xiro-search/` | the public search endpoint (Deno, no dependencies) |
| `functions/xiro-suggest/` | prefix suggestions |
| `bench/bench_cloud.py` | 257 held-out queries through the public API, compared with the local build |
| `bench/bench_rpc.py` | database-side latency and concurrency, without the edge layer |

Read `docs/XIRO_CLOUD_ARCHITECTURE.md` first, then
`docs/XIRO_CLOUD_DEPLOY.md`, then the numbers in `docs/XIRO_CLOUD_BENCH.md`.

Quick start:

```bash
set -a; . ~/.xiro-cloud.env; set +a
# 0008 and 0009 create the bm25 term tables; 0008's rebuild function is run
# separately afterwards (it takes ~2 minutes and needs a raised statement timeout):
#   psql ... -c "set statement_timeout='900s'; select * from xiro_rebuild_term_index();"
for f in cloud/migrations/00*.sql; do psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f "$f"; done
python3 cloud/import/export_sqlite.py --db search/data/index.db --out /var/tmp/cloud
(cd /var/tmp/cloud && psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f "$OLDPWD/cloud/import/0001_import.sql" \
    && psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f "$OLDPWD/cloud/import/0002_sites.sql")
python3 cloud/bench/bench_cloud.py --local /var/tmp/eval3/local.json --out /var/tmp/cloud/bench.json
```

## Browser integration (round 9)

`../docs/XIRO_CLOUD_BENCH.md` §11 is the contract for how the browser talks to this
API: `xiro://search?q=…` fetches `?q=&web=0&per_page=10&page=N` with the publishable
key, renders the JSON itself, and falls back to the local index when the fetch fails.
The publishable key is the only credential in the client; the service-role key stays
here.

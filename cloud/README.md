# XIRO Cloud Search (prototype)

A Supabase-backed copy of XIRO Search: Postgres for the index, an Edge Function
for the read path, crawler workers that lease work from the database.

**Status: prototype, measured, not shipped.** The bundled local index and the
`xiro-search serve` daemon are untouched and remain the default. Nothing here
deletes them, and the migration is gated on the comparison in
`docs/XIRO_CLOUD_BENCH.md`.

| path | what it is |
|---|---|
| `migrations/` | schema, search functions, RLS, stemmer, navigational registry, typo correction — applied in filename order |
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
for f in cloud/migrations/000*.sql; do psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f "$f"; done
python3 cloud/import/export_sqlite.py --db search/data/index.db --out /var/tmp/cloud
(cd /var/tmp/cloud && psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f "$OLDPWD/cloud/import/0001_import.sql" \
    && psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f "$OLDPWD/cloud/import/0002_sites.sql")
python3 cloud/bench/bench_cloud.py --local /var/tmp/eval3/local.json --out /var/tmp/cloud/bench.json
```

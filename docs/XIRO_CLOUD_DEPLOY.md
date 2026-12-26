# XIRO Cloud Search — deployment instructions (round 8 prototype)

Everything here was run against a live project while writing it: Postgres 17 in
`ap-south-1`, free plan, project ref `hcndeseeuflgnqpbzoor`. Commands are
in order; nothing is destructive to the existing local search.

The local build keeps working throughout. Cloud is additive until the comparison
in `docs/XIRO_CLOUD_BENCH.md` says otherwise.

---

## 0. What you need

| thing | why | free? |
|---|---|---|
| Supabase project (free) | Postgres + Edge Functions | yes, 2 active projects |
| `psql` client | migrations and the bulk import | yes |
| Python 3.11+ | export + benchmarks | yes |
| (optional) an always-on host | SearXNG gateway and crawler workers | depends — see round 7 |

No credit card is required for the prototype. The free plan's real limits (500 MB
database, 5 GB egress, 500 000 Edge invocations, pause after 7 idle days) are
budgeted in `docs/XIRO_CLOUD_ARCHITECTURE.md` §7.

---

## 1. Create the project

Dashboard → New project, region nearest your users (for Lahore: `ap-south-1`),
plan Free. Note the project ref and the database password.

Put credentials in a file **outside the repo**, e.g. `~/.xiro-cloud.env`,
mode 600:

```bash
XIRO_CLOUD_URL=https://<ref>.supabase.co
XIRO_CLOUD_ANON_KEY=<publishable key>
XIRO_CLOUD_DB_URL=postgresql://postgres.<ref>:<password>@aws-1-<region>.pooler.supabase.com:5432/postgres
```

`.gitignore` already covers `cloud/.env*`. The service-role key is never needed
on this machine: Edge Functions receive it from the platform.

> The pooler host name is region-specific (`aws-0-…` or `aws-1-…`). If `psql`
> answers `tenant/user … not found`, the host is wrong, not the password.

---

## 2. Apply the schema

```bash
set -a; . ~/.xiro-cloud.env; set +a
for f in cloud/migrations/000*.sql; do
  echo "== $f"
  psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -q -f "$f"
done
```

Expected: seven migrations, no errors. Verify:

```bash
psql "$XIRO_CLOUD_DB_URL" -c "\dt" \
     -c "select proname from pg_proc where proname like 'xiro%' order by 1;"
```

You should see the eight tables (`domains`, `pages`, `page_versions`,
`crawl_frontier`, `crawl_jobs`, `sitemap_sources`, `search_metadata`,
`provider_health`), `official_sites`, and nine `xiro_*` functions.

---

## 3. Import the existing index

```bash
python3 cloud/import/export_sqlite.py --db search/data/index.db --out /var/tmp/cloud
cd /var/tmp/cloud
psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f <repo>/cloud/import/0001_import.sql
psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f <repo>/cloud/import/0002_sites.sql
```

Measured on this machine: **1 m 50 s** for 5 028 pages / 231 domains / 6 162
frontier rows / 5 028 page versions, and 95 MB of database afterwards. The import
is idempotent (`on conflict (url) do update`), so re-running it refreshes rather
than duplicating.

The navigational registry (`search/data/sites.tsv`) goes into `official_sites` —
without it, `google`, `reddit` and `gmail` have nothing to answer with, because
those sites are not crawlable.

---

## 4. Deploy the functions

Either with the Supabase CLI:

```bash
supabase link --project-ref <ref>
supabase functions deploy xiro-search --no-verify-jwt=false
supabase functions deploy xiro-suggest
```

or through the dashboard's function editor, pasting
`cloud/functions/xiro-search/index.ts` and `cloud/functions/xiro-suggest/index.ts`.

Both need `verify_jwt: true` (the default) so the platform rejects anonymous
calls that do not even carry the publishable key.

Optional secrets, only if you run the round-7 web gateway:

```bash
supabase secrets set XIRO_GATEWAY_URL=https://gateway.example.com \
                     XIRO_GATEWAY_TOKEN=<long random>
```

Without them the `web` block of the response is `{"state":"not_configured"}` and
the API is index-only — which is a supported configuration, not an error.

---

## 5. Verify

```bash
curl -s "$XIRO_CLOUD_URL/functions/v1/xiro-search?q=rust%20programming%20language&per_page=3" \
     -H "apikey: $XIRO_CLOUD_ANON_KEY" \
     -H "authorization: Bearer $XIRO_CLOUD_ANON_KEY" | jq '.total, .took_ms, .results[0]'
```

Checks that matter:

1. `results[].source` is `xiro-index` for crawled pages and `registry` for the
   official card. A registry card must never be presented as indexed content.
2. `total` is present, so the client can paginate without a second call.
3. No response contains a `body` field.
4. `curl` without the `apikey` header returns 401 (from the platform).
5. `curl "$XIRO_CLOUD_URL/rest/v1/pages?select=*" -H "apikey: <anon>"` returns
   `[]` — RLS with no policies, so a leaked publishable key cannot read the corpus.

---

## 6. Keep the free project alive

A free project **pauses after 7 days without activity**, and a paused project
returns errors to every client at once. Either:

* real traffic, or
* an uptime monitor hitting the API every 3 days (`GET …/xiro-search?q=ping`), or
* Pro, which does not pause.

Backups are **not** included on Free. Schedule a dump you control:

```bash
pg_dump "$XIRO_CLOUD_DB_URL" --schema=public --no-owner \
  | gzip > backups/xiro-cloud-$(date +%F).sql.gz
```

Store it off-platform. A bad migration on Free is unrecoverable otherwise.

---

## 7. Crawler workers

The existing Rust binary gains a cloud mode (design in
`docs/XIRO_CLOUD_ARCHITECTURE.md` §5) that leases work from `crawl_frontier`.
Until that lands, the queue can be exercised directly:

```sql
select * from xiro_claim_urls('worker-1', 5, interval '2 minutes');
select xiro_finish_job(<job_id>, true, 200, 18234);
select xiro_reap_jobs();          -- return leases from dead workers
```

Rules the worker must follow, all of them already true of the local crawler:
respect `robots.txt`, one request per host per second, conditional GETs against
`sitemap_sources.etag` / `last_modified`, and no crawling of anything that
refuses a crawler in the first place.

Workers run **outside** Supabase: Edge Functions have a 150-second wall clock, no
disk, and no business holding a crawl lease.

---

## 8. What it costs

| plan | cost | database | egress | invocations | pausing |
|---|---|---|---|---|---|
| Free | $0 | 500 MB (≈ 25 000 pages at the measured 18 KB/page) | 5 GB + 5 GB cached | 500 000/month ≈ 16 600/day | after 7 idle days |
| Pro | $25/month | 8 GB (≈ 400 000 pages) | 250 GB | 2 M/month | never |

At ten results per search the payload is ~1.6 KB, so **invocations, not egress,
are the binding limit** on Free. The prototype's 5 028-page corpus uses 95 MB —
19 % of the free quota.

Nothing here requires a paid API, and the only recurring cost of the cloud layer
is the optional SearXNG gateway host from round 7, which is needed only if the
web block is wanted.

---

## 9. Rollback

* Cloud off: stop calling the function. The bundled index and daemon are
  untouched by every step above.
* Schema corrections: `cloud/migrations` are additive and numbered; write the
  next one rather than editing an applied one.
* Data: re-run `0001_import.sql` from the SQLite export — it is idempotent and
  the local database is still the source of truth during the prototype.

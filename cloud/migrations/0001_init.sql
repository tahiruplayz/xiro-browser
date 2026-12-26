-- XIRO Cloud Search — initial schema (round 8 prototype)
--
-- Design notes that matter more than the DDL:
--
-- * `pages` keeps the document so the index can be rebuilt, but nothing in the
--   read path returns `body`. The browser only ever sees the compact payload
--   from `xiro_search()` (url, title, snippet, host, kind, published_at, score).
-- * `body_stems` is a stemmed, de-duplicated term list built by the same
--   stemmer the local SQLite index uses. Indexing that instead of raw prose
--   keeps ranking parity with the desktop build across languages Postgres does
--   not have dictionaries for (Urdu, Roman Urdu, romanised Hindi).
-- * The frontier is a queue in the database, not a file: workers lease rows
--   with SELECT ... FOR UPDATE SKIP LOCKED, so any number of crawler processes
--   can run without coordinating with each other or with the API.
-- * Every table is protected by RLS with no policies: the API reaches data only
--   through SECURITY DEFINER functions.

create extension if not exists pg_trgm;
create extension if not exists pgcrypto;   -- digest() for query hashes and content hashes

-- ---------------------------------------------------------------- domains ---
create table if not exists domains (
    id          bigint generated always as identity primary key,
    host        text not null unique,
    pages       integer not null default 0,
    inbound     integer not null default 0,
    score       real not null default 0,
    last_ok     timestamptz,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);

-- ------------------------------------------------------------------ pages ---
create table if not exists pages (
    id            bigint generated always as identity primary key,
    domain_id     bigint not null references domains(id) on delete cascade,
    url           text not null unique,
    path          text not null default '/',
    title         text not null default '',
    description   text not null default '',
    body          text not null default '',
    body_stems    text not null default '',
    headings      text not null default '',
    anchors       text not null default '',
    lang          text not null default 'en',
    site          text not null default '',
    author        text not null default '',
    kind          text not null default 'web',
    image         text,
    video         text,
    favicon       text,
    published_at  timestamptz,
    fetched_at    timestamptz not null default now(),
    simhash       bigint not null default 0,
    word_count    integer not null default 0,
    status        integer not null default 200,
    content_hash  bytea,
    search_vector tsvector,
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now()
);

comment on column pages.body is
    'Full text, kept for rebuilds and snippets. Never returned by the search API.';
comment on column pages.body_stems is
    'Stemmed unique terms, indexed with the simple dictionary for parity with the local index.';

create index if not exists pages_search_vector_idx on pages using gin (search_vector);
create index if not exists pages_title_trgm_idx on pages using gin (title gin_trgm_ops);
create index if not exists pages_domain_idx on pages (domain_id);
create index if not exists pages_kind_idx on pages (kind);
create index if not exists pages_published_idx on pages (published_at desc nulls last)
    where published_at is not null;
-- Not unique: two URLs can carry the same title and body (mirrors, print views).
-- Near-duplicates are handled by simhash, not by refusing the insert.
create index if not exists pages_content_hash_idx on pages (content_hash)
    where content_hash is not null;

-- --------------------------------------------------------- page_versions ---
-- One row per crawl that found different content. Lets the index answer "what
-- did this page look like when we last matched it" and gives the crawler a place
-- to record change frequency without touching the live row.
create table if not exists page_versions (
    id           bigint generated always as identity primary key,
    page_id      bigint not null references pages(id) on delete cascade,
    version      integer not null,
    title        text not null default '',
    description  text not null default '',
    body_length  integer not null default 0,
    content_hash bytea,
    fetched_at   timestamptz not null default now(),
    unique (page_id, version)
);
create index if not exists page_versions_page_idx on page_versions (page_id, version desc);

-- --------------------------------------------------------- crawl_frontier ---
create table if not exists crawl_frontier (
    id             bigint generated always as identity primary key,
    url            text not null unique,
    host           text not null,
    domain_id      bigint references domains(id) on delete cascade,
    depth          smallint not null default 0,
    priority       real not null default 0,
    state          text not null default 'queued'
                   check (state in ('queued', 'leased', 'done', 'failed', 'skipped')),
    attempts       smallint not null default 0,
    discovered_at  timestamptz not null default now(),
    next_attempt_at timestamptz not null default now(),
    last_error     text,
    updated_at     timestamptz not null default now()
);
-- The claim query filters on state and orders by priority; a partial index keeps
-- it proportional to the queue rather than to the table.
create index if not exists crawl_frontier_claim_idx
    on crawl_frontier (priority desc, next_attempt_at asc, id asc)
    where state = 'queued';
create index if not exists crawl_frontier_host_idx on crawl_frontier (host, state);
create index if not exists crawl_frontier_stale_idx on crawl_frontier (next_attempt_at)
    where state in ('queued', 'leased');

-- ------------------------------------------------------------- crawl_jobs ---
-- A lease per fetch. If a worker dies, its lease expires and the frontier row is
-- returned to the queue by xiro_reap_jobs() — no manual cleanup.
create table if not exists crawl_jobs (
    id           bigint generated always as identity primary key,
    frontier_id  bigint not null references crawl_frontier(id) on delete cascade,
    worker       text not null,
    kind         text not null default 'fetch' check (kind in ('fetch', 'sitemap')),
    state        text not null default 'running'
                 check (state in ('running', 'done', 'failed', 'abandoned')),
    leased_until timestamptz not null default now() + interval '2 minutes',
    started_at   timestamptz not null default now(),
    finished_at  timestamptz,
    http_status  integer,
    bytes        integer,
    error        text
);
create index if not exists crawl_jobs_running_idx on crawl_jobs (leased_until)
    where state = 'running';
create index if not exists crawl_jobs_frontier_idx on crawl_jobs (frontier_id);

-- -------------------------------------------------------- sitemap_sources ---
create table if not exists sitemap_sources (
    id              bigint generated always as identity primary key,
    host            text not null,
    url             text not null unique,
    last_fetched_at timestamptz,
    last_status     integer,
    etag            text,
    last_modified   text,
    urls_found      integer not null default 0,
    next_fetch_at   timestamptz not null default now(),
    error           text
);
create index if not exists sitemap_sources_due_idx on sitemap_sources (next_fetch_at);

-- -------------------------------------------------------- search_metadata ---
-- Per-query aggregates: popularity for ranking/suggest, latency for monitoring,
-- and the raw text so the suggestion box can work before a page is indexed.
create table if not exists search_metadata (
    id             bigint generated always as identity primary key,
    query_hash     bytea not null unique,
    query_text     text not null,
    searches       bigint not null default 0,
    zero_results   bigint not null default 0,
    provider_hits  bigint not null default 0,
    avg_latency_ms real not null default 0,
    last_seen      timestamptz not null default now()
);
create index if not exists search_metadata_trgm_idx
    on search_metadata using gin (query_text gin_trgm_ops);
create index if not exists search_metadata_popular_idx on search_metadata (searches desc);

-- --------------------------------------------------------- provider_health ---
-- Written by the gateway process that talks to SearXNG, read by the API so a
-- paused provider is one query, not a timeout per request.
create table if not exists provider_health (
    name                  text primary key,
    state                 text not null default 'closed'
                          check (state in ('closed', 'open', 'half-open')),
    consecutive_failures  integer not null default 0,
    cooldown_ms           integer not null default 30000,
    retry_after           timestamptz,
    total_ok              bigint not null default 0,
    total_failed          bigint not null default 0,
    p50_ms                real,
    p95_ms                real,
    last_error            text,
    last_ok_at            timestamptz,
    updated_at            timestamptz not null default now()
);

insert into provider_health (name)
values ('searxng')
on conflict (name) do nothing;

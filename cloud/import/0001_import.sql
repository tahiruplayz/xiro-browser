-- XIRO Cloud Search — import a local SQLite export into Postgres.
--
-- Run from the directory holding the CSVs:
--     psql "$XIRO_CLOUD_DB_URL" -v ON_ERROR_STOP=1 -f 0001_import.sql
--
-- Design: COPY into unlogged staging tables, then one set-based INSERT that lets
-- the database compute `body_stems` and `search_vector` with the same functions
-- the crawler uses later. 5 000 documents take a few seconds; doing it row by row
-- through a function would take minutes and would hide the shape of the data.

begin;

create schema if not exists staging;
drop table if exists staging.pages;
drop table if exists staging.domains;
drop table if exists staging.frontier;
drop table if exists staging.crawl_meta;

create unlogged table staging.pages (
    url          text,
    host         text,
    title        text,
    description  text,
    body         text,
    headings     text,
    anchors      text,
    lang         text,
    site         text,
    author       text,
    kind         text,
    image        text,
    video        text,
    favicon      text,
    published_at text,
    word_count   integer,
    status       integer,
    simhash      text
);

create unlogged table staging.domains (
    host    text,
    pages   integer,
    inbound integer,
    score   real,
    last_ok text
);

create unlogged table staging.frontier (
    url        text,
    host       text,
    depth      smallint,
    priority   real,
    state      text,
    attempts   smallint,
    last_error text
);

create unlogged table staging.crawl_meta (
    key   text,
    value text
);

\copy staging.pages from 'pages.csv' with (format csv, header true)
\copy staging.domains from 'domains.csv' with (format csv, header true)
\copy staging.frontier from 'frontier.csv' with (format csv, header true)
\copy staging.crawl_meta from 'crawl_meta.csv' with (format csv, header true)

-- ---------------------------------------------------------------- domains --
insert into domains (host, pages, inbound, score, last_ok)
select lower(btrim(host)),
       coalesce(max(pages), 0),
       coalesce(max(inbound), 0),
       coalesce(max(score), 0),
       case when max(last_ok) is null or max(last_ok) = '' then null
            else to_timestamp(max(last_ok)::bigint) end
from staging.domains
where host is not null and btrim(host) <> ''
group by lower(btrim(host))
on conflict (host) do update set
    pages      = greatest(domains.pages, excluded.pages),
    inbound    = excluded.inbound,
    score      = excluded.score,
    last_ok    = coalesce(excluded.last_ok, domains.last_ok),
    updated_at = now();

-- ------------------------------------------------------------------ pages --
insert into pages (
    domain_id, url, path, title, description, body, body_stems, headings, anchors,
    lang, site, author, kind, image, video, favicon, published_at, word_count,
    status, simhash, content_hash, search_vector, fetched_at, updated_at
)
select
    d.id,
    s.url,
    coalesce(nullif(regexp_replace(s.url, '^[a-zA-Z]+://[^/]+', ''), ''), '/'),
    coalesce(s.title, ''),
    coalesce(s.description, ''),
    coalesce(s.body, ''),
    -- one implementation of "what are this document's terms", used at ingest and
    -- at query time
    xiro_terms(coalesce(s.title, '') || ' ' || coalesce(s.headings, '') || ' ' ||
               coalesce(s.body, '') || ' ' || coalesce(s.anchors, '')),
    coalesce(s.headings, ''),
    coalesce(s.anchors, ''),
    coalesce(nullif(s.lang, ''), 'en'),
    coalesce(s.site, ''),
    coalesce(s.author, ''),
    coalesce(nullif(s.kind, ''), 'web'),
    nullif(s.image, ''),
    nullif(s.video, ''),
    nullif(s.favicon, ''),
    case when s.published_at is null or s.published_at = '' then null
         else to_timestamp(s.published_at::bigint) end,
    coalesce(s.word_count, 0),
    coalesce(s.status, 200),
    case when s.simhash is null or s.simhash = '' then 0 else s.simhash::bigint end,
    sha256(convert_to(coalesce(s.title, '') || E'\n' || coalesce(s.body, ''), 'UTF8')),
    setweight(to_tsvector('simple', coalesce(s.title, '')), 'A') ||
    setweight(to_tsvector('simple', coalesce(s.description, '')), 'B') ||
    setweight(to_tsvector('simple', xiro_terms(coalesce(s.title, '') || ' ' ||
               coalesce(s.headings, '') || ' ' || coalesce(s.body, '') || ' ' ||
               coalesce(s.anchors, ''))), 'C') ||
    setweight(to_tsvector('simple', coalesce(s.anchors, '') || ' ' ||
               coalesce(s.headings, '')), 'D'),
    now(), now()
from staging.pages s
join domains d on d.host = lower(btrim(s.host))
where s.url is not null and s.url like 'http%'
on conflict (url) do update set
    title         = excluded.title,
    description   = excluded.description,
    body          = excluded.body,
    body_stems    = excluded.body_stems,
    headings      = excluded.headings,
    anchors       = excluded.anchors,
    lang          = excluded.lang,
    site          = excluded.site,
    author        = excluded.author,
    kind          = excluded.kind,
    image         = excluded.image,
    video         = excluded.video,
    favicon       = excluded.favicon,
    published_at  = excluded.published_at,
    word_count    = excluded.word_count,
    status        = excluded.status,
    simhash       = excluded.simhash,
    content_hash  = excluded.content_hash,
    search_vector = excluded.search_vector,
    updated_at    = now();

-- First version for every imported page, so page_versions starts complete rather
-- than only from the next recrawl onwards.
insert into page_versions (page_id, version, title, description, body_length,
                           content_hash, fetched_at)
select id, 1, title, description, length(body), content_hash, fetched_at
from pages
where not exists (select 1 from page_versions v where v.page_id = pages.id);

-- --------------------------------------------------------------- frontier --
insert into crawl_frontier (url, host, domain_id, depth, priority, state, attempts,
                            last_error)
select s.url,
       lower(btrim(s.host)),
       d.id,
       coalesce(s.depth, 1),
       coalesce(s.priority, 0.5),
       coalesce(nullif(s.state, ''), 'queued'),
       coalesce(s.attempts, 0),
       nullif(s.last_error, '')
from staging.frontier s
left join domains d on d.host = lower(btrim(s.host))
where s.url like 'http%'
on conflict (url) do nothing;

-- ------------------------------------------------------------- statistics --
analyze pages;
analyze domains;
analyze crawl_frontier;

commit;

-- Report: what the cloud index now holds.
select 'pages'            as what, count(*)::text as n from pages
union all select 'domains',           count(*)::text from domains
union all select 'page_versions',     count(*)::text from page_versions
union all select 'crawl_frontier',    count(*)::text from crawl_frontier
union all select 'with search_vector', count(*)::text from pages where search_vector is not null
union all select 'database size',     pg_size_pretty(pg_database_size(current_database()));

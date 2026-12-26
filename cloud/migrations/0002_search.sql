-- XIRO Cloud Search — read path, ingest path and the crawler queue contract.
--
-- Everything the browser can call is a SECURITY DEFINER function with a pinned
-- search_path. No table is readable directly, and no function returns `body`.

-- ---------------------------------------------------------------- scoring ---
-- The local build's ranker, transcribed:
--     score = -bm25  (+8 * title coverage, +7 phrase, +4 every query word in the
--             title, +1.5 all words in title/description, +2 * domain score,
--             +5 navigational, +0.8 path hit, +2.5 * freshness for news,
--             -1.2 short page, -0.5 long title, -0.7 shouting title, +0.3 shallow)
-- ts_rank_cd with {D,C,B,A} = {0.05,0.1,0.2,1.0} stands in for bm25: it is
-- also a term-frequency/coverage rank, and the boosts that actually decide
-- order are computed explicitly below, so the two rankers agree on what a
-- "good" page is even though the numbers differ.

create or replace function xiro_search(
    q_raw       text,
    page_no     integer default 1,
    per_page    integer default 10,
    kind_filter text default null
)
returns table (
    url          text,
    title        text,
    snippet      text,
    host         text,
    kind         text,
    published_at timestamptz,
    word_count   integer,
    score        real,
    total        bigint
)
language sql
stable
security definer
set search_path = public, pg_temp
as $$
with params as (
    select
        greatest(1, least(coalesce(page_no, 1), 50))                        as page_no,
        greatest(1, least(coalesce(per_page, 10), 50))                       as per_page,
        coalesce(nullif(btrim(q_raw), ''), '')                               as raw,
        lower(coalesce(nullif(btrim(q_raw), ''), ''))                        as raw_lower,
        phraseto_tsquery('simple', coalesce(nullif(btrim(q_raw), ''), ''))  as phrase,
        xiro_tsquery(q_raw)                                                  as tsq
),
tokens as (
    select p.raw_lower,
           regexp_split_to_table(p.raw_lower, '[^[:alnum:]_]+') as token
    from params p
),
token_list as (
    select array_agg(distinct token) filter (where length(token) > 1) as tokens,
           count(distinct token) filter (where length(token) > 1)     as n
    from tokens
),
scored as (
    select
        pages.id,
        pages.url,
        pages.title,
        pages.description,
        pages.path,
        pages.kind,
        pages.published_at,
        pages.word_count,
        domains.host,
        domains.score as domain_score,
        (
            -- base relevance
            10.0 * ts_rank_cd('{0.05,0.1,0.2,1.0}', pages.search_vector, (select tsq from params), 32)
            -- how much of the query the title accounts for
            + 8.0 * coalesce((
                select count(*)::real from unnest((select tokens from token_list)) as t(token)
                where to_tsvector('simple', pages.title) @@ plainto_tsquery('simple', t.token)
              ) / nullif((select n from token_list), 0), 0)
            -- the query as a phrase in the title is the strongest signal
            + case when to_tsvector('simple', pages.title) @@ (select phrase from params)
                   then 7.0 else 0 end
            -- every query word appears somewhere in the title
            + case when (select n from token_list) > 0
                     and to_tsvector('simple', pages.title) @@ (select tsq from params)
                   then 4.0 else 0 end
            -- all words in the page's headline fields
            + case when to_tsvector('simple', pages.title || ' ' || pages.description)
                        @@ (select tsq from params)
                   then 1.5 else 0 end
            + 2.0 * domains.score
            -- navigational: a single token that the host starts with or spells out
            + case when (select n from token_list) = 1
                     and (
                         replace(domains.host, 'www.', '') like (select raw_lower from params) || '%'
                         or replace(domains.host, '.', ' ') like '%' || (select raw_lower from params) || '%'
                     )
                   then 5.0 else 0 end
            + case when pages.path ilike '%' || (select raw_lower from params) || '%'
                   then 0.8 else 0 end
            -- freshness, only for pages that claim to be news
            + case when pages.kind = 'news' or pages.published_at is not null
                   then 2.5 * case
                        when pages.published_at is null then 0.0
                        else greatest(0.0, 1.0 - (extract(epoch from (now() - pages.published_at)) / 2592000.0))
                   end
                   else 0 end
            -- demotions, all of them carried over from the local ranker
            - case when pages.word_count < 60 then 1.2 else 0 end
            - case when length(pages.title) > 110 then 0.5 else 0 end
            - case when length(regexp_replace(pages.title, '[^A-Z]', '', 'g')) > length(pages.title) / 2
                   then 0.7 else 0 end
            + case when (length(pages.path) - length(replace(pages.path, '/', ''))) <= 2
                   then 0.3 else 0 end
            + case when kind_filter is not null and pages.kind = kind_filter then 2.0 else 0 end
        )::real as score
    from pages
    join domains on domains.id = pages.domain_id
    cross join params prm
    where prm.tsq is not null
      and pages.search_vector @@ prm.tsq
      and (kind_filter is null or pages.kind = kind_filter)
),
deduped as (
    -- One row per title, and at most three rows per host unless the page is
    -- otherwise full: the same rule the local ranker applies.
    select s.*,
           row_number() over (partition by lower(s.title) order by s.score desc) as title_rank,
           row_number() over (partition by s.host order by s.score desc)         as host_rank
    from scored s
),
chosen as (
    select * from deduped
    where title_rank = 1
      and (host_rank <= 3 or (select count(*) from deduped) <= (select per_page from params))
)
select
    c.url,
    c.title,
    -- compact snippet: the description, capped. Never the document body.
    left(coalesce(nullif(c.description, ''), ''), 240) as snippet,
    c.host,
    c.kind,
    c.published_at,
    c.word_count,
    c.score,
    count(*) over () as total
from chosen c
order by c.score desc, c.url asc
limit (select per_page from params)
offset ((select page_no from params) - 1) * (select per_page from params);
$$;

comment on function xiro_search(text, integer, integer, text) is
    'Compact, paginated search. Returns at most per_page rows and never the body.';

-- ------------------------------------------------------------------ budget ---
-- One cheap pre-flight the edge function calls first: how many pages would match,
-- and how big the corpus is, so the API can answer "0 results" without running
-- the full ranking query.
create or replace function xiro_match_count(q text)
returns bigint
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    select count(*) from pages
    where xiro_tsquery(q) is not null
      and search_vector @@ xiro_tsquery(q);
$$;

-- ---------------------------------------------------------------- suggest ---
create or replace function xiro_suggest(prefix text, max_rows integer default 8)
returns table (suggestion text)
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    with q as (select lower(btrim(coalesce(prefix, ''))) as p)
    select x.suggestion
    from (
        select sm.query_text as suggestion,
               sm.searches::real as weight,
               1 as source
        from search_metadata sm, q
        where q.p <> '' and sm.query_text ilike q.p || '%'
        union all
        select lower(pg.title) as suggestion, 100.0 as weight, 2 as source
        from pages pg, q
        where q.p <> '' and lower(pg.title) ilike q.p || '%'
        limit 40
    ) x
    where x.suggestion <> ''
    group by x.suggestion
    order by max(x.weight) desc, length(x.suggestion) asc
    limit greatest(1, least(coalesce(max_rows, 8), 20));
$$;

-- ------------------------------------------------------------ search stats ---
-- Called after each answer. Deliberately an upsert on a hash: no unbounded growth
-- from one-off queries, and no query text stored twice.
create or replace function xiro_record_search(
    q_text        text,
    latency_ms    real,
    zero_results  boolean default false,
    provider_used boolean default false
)
returns void
language sql
security definer
set search_path = public, pg_temp
as $$
    insert into search_metadata as sm (query_hash, query_text, searches, zero_results,
                                       provider_hits, avg_latency_ms, last_seen)
    values (sha256(convert_to(lower(btrim(q_text)), 'UTF8')), btrim(q_text), 1,
            case when zero_results then 1 else 0 end,
            case when provider_used then 1 else 0 end,
            coalesce(latency_ms, 0), now())
    on conflict (query_hash) do update set
        searches       = sm.searches + 1,
        zero_results   = sm.zero_results + case when $3 then 1 else 0 end,
        provider_hits  = sm.provider_hits + case when $4 then 1 else 0 end,
        -- running mean, so a slow first query does not distort the average forever
        avg_latency_ms = ((sm.avg_latency_ms * sm.searches) + coalesce(latency_ms, 0))
                         / (sm.searches + 1),
        last_seen      = now();
$$;

-- ------------------------------------------------------------- ingest path --
-- Upsert a page and its domain in one statement. Returns the page id. Workers
-- call this; nothing else does. A changed content_hash appends a page_version.
create or replace function xiro_upsert_page(
    p_url          text,
    p_title        text,
    p_description  text,
    p_body         text,
    p_body_stems   text,
    p_headings     text default '',
    p_anchors      text default '',
    p_lang         text default 'en',
    p_site         text default '',
    p_author       text default '',
    p_kind         text default 'web',
    p_image        text default null,
    p_video        text default null,
    p_favicon      text default null,
    p_published_at timestamptz default null,
    p_word_count   integer default 0,
    p_status       integer default 200,
    p_simhash      bigint default 0
)
returns bigint
language plpgsql
security definer
set search_path = public, pg_temp
as $$
declare
    v_host        text;
    v_path        text;
    v_domain_id   bigint;
    v_page_id     bigint;
    v_hash        bytea := sha256(convert_to(coalesce(p_title, '') || E'\n' || coalesce(p_body, ''), 'UTF8'));
    v_version     integer;
begin
    v_host := lower(split_part(regexp_replace(p_url, '^[a-zA-Z]+://', ''), '/', 1));
    v_path := coalesce('/' || nullif(substr(regexp_replace(p_url, '^[a-zA-Z]+://[^/]+', ''), 2, 512), ''), '/');
    if v_host = '' then
        raise exception 'xiro_upsert_page: no host in %', p_url;
    end if;

    insert into domains (host) values (v_host)
    on conflict (host) do update set updated_at = now()
    returning id into v_domain_id;

    insert into pages (
        domain_id, url, path, title, description, body, body_stems, headings, anchors,
        lang, site, author, kind, image, video, favicon, published_at, word_count,
        status, simhash, content_hash, search_vector, fetched_at, updated_at
    ) values (
        v_domain_id, p_url, v_path, coalesce(p_title, ''), coalesce(p_description, ''),
        coalesce(p_body, ''), coalesce(p_body_stems, ''), coalesce(p_headings, ''),
        coalesce(p_anchors, ''), coalesce(p_lang, 'en'), coalesce(p_site, ''),
        coalesce(p_author, ''), coalesce(p_kind, 'web'), p_image, p_video, p_favicon,
        p_published_at, coalesce(p_word_count, 0), coalesce(p_status, 200),
        coalesce(p_simhash, 0), v_hash,
        -- A/B/C/D weighting mirrors the local FTS5 column weights (title 8,
        -- description 4, body stems 3, anchors 2).
        setweight(to_tsvector('simple', coalesce(p_title, '')), 'A') ||
        setweight(to_tsvector('simple', coalesce(p_description, '')), 'B') ||
        setweight(to_tsvector('simple', coalesce(p_body_stems, '')), 'C') ||
        setweight(to_tsvector('simple', coalesce(p_anchors, '') || ' ' || coalesce(p_headings, '')), 'D'),
        now(), now()
    )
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
        search_vector = excluded.search_vector,
        fetched_at    = now(),
        updated_at    = now()
    returning id into v_page_id;

    -- Version history only when the content actually changed.
    if not exists (
        select 1 from page_versions
        where page_id = v_page_id and content_hash = v_hash
    ) then
        select coalesce(max(version), 0) + 1 into v_version
        from page_versions where page_id = v_page_id;

        insert into page_versions (page_id, version, title, description, body_length,
                                   content_hash, fetched_at)
        values (v_page_id, v_version, coalesce(p_title, ''), coalesce(p_description, ''),
                length(coalesce(p_body, '')), v_hash, now());
    end if;

    update domains d
    set pages = (select count(*) from pages where domain_id = d.id),
        updated_at = now()
    where d.id = v_domain_id;

    return v_page_id;
end;
$$;

-- ------------------------------------------------------- crawler queue API ---
-- Claim up to N frontier rows for one worker. FOR UPDATE SKIP LOCKED is the whole
-- coordination mechanism: no locks are held while fetching, and two workers can
-- never take the same URL.
create or replace function xiro_claim_urls(
    p_worker  text,
    p_limit   integer default 5,
    p_lease   interval default interval '2 minutes'
)
returns table (job_id bigint, frontier_id bigint, url text, host text, depth smallint)
language plpgsql
security definer
set search_path = public, pg_temp
as $$
begin
    return query
    with picked as (
        select f.id, f.url, f.host, f.depth
        from crawl_frontier f
        where f.state = 'queued'
          and f.next_attempt_at <= now()
        order by f.priority desc, f.next_attempt_at asc, f.id asc
        for update skip locked
        limit greatest(1, least(coalesce(p_limit, 5), 50))
    ),
    leased as (
        update crawl_frontier f
        set state = 'leased', attempts = f.attempts + 1, updated_at = now()
        from picked p
        where f.id = p.id
        returning f.id, f.url, f.host, f.depth
    ),
    jobs as (
        insert into crawl_jobs (frontier_id, worker, kind, state, leased_until)
        select l.id, p_worker, 'fetch', 'running', now() + p_lease from leased l
        returning crawl_jobs.id, crawl_jobs.frontier_id
    )
    select j.id, j.frontier_id, l.url, l.host, l.depth
    from jobs j join leased l on l.id = j.frontier_id;
end;
$$;

create or replace function xiro_finish_job(
    p_job_id      bigint,
    p_ok          boolean,
    p_http_status integer default null,
    p_bytes       integer default null,
    p_error       text default null,
    p_requeue_in  interval default interval '1 hour'
)
returns void
language plpgsql
security definer
set search_path = public, pg_temp
as $$
declare
    v_frontier bigint;
begin
    update crawl_jobs
    set state = case when p_ok then 'done' else 'failed' end,
        finished_at = now(),
        http_status = p_http_status,
        bytes = p_bytes,
        error = p_error
    where id = p_job_id
    returning frontier_id into v_frontier;

    if v_frontier is null then
        return;
    end if;

    if p_ok then
        update crawl_frontier
        set state = 'done', last_error = null, updated_at = now()
        where id = v_frontier;
    else
        update crawl_frontier
        set state = case when attempts >= 4 then 'failed' else 'queued' end,
            next_attempt_at = now() + p_requeue_in * (1 + attempts),
            last_error = left(coalesce(p_error, 'error'), 500),
            updated_at = now()
        where id = v_frontier;
    end if;
end;
$$;

-- Return leases from workers that died mid-fetch. Cheap, and safe to run often.
create or replace function xiro_reap_jobs()
returns integer
language plpgsql
security definer
set search_path = public, pg_temp
as $$
declare
    v_count integer;
begin
    with expired as (
        update crawl_jobs
        set state = 'abandoned', finished_at = now(), error = coalesce(error, 'lease expired')
        where state = 'running' and leased_until < now()
        returning frontier_id
    )
    update crawl_frontier f
    set state = 'queued', next_attempt_at = now() + interval '5 minutes', updated_at = now()
    from expired e
    where f.id = e.frontier_id and f.state = 'leased';

    get diagnostics v_count = row_count;
    return v_count;
end;
$$;

create or replace function xiro_enqueue_urls(p_urls text[], p_host text default null, p_depth smallint default 1)
returns integer
language sql
security definer
set search_path = public, pg_temp
as $$
    with inserted as (
        insert into crawl_frontier (url, host, depth, priority, state)
        select distinct u,
               coalesce(p_host, lower(split_part(regexp_replace(u, '^[a-zA-Z]+://', ''), '/', 1))),
               coalesce(p_depth, 1), 0.5, 'queued'
        from unnest(p_urls) as u
        where u like 'http%'
        on conflict (url) do nothing
        returning 1
    )
    select count(*)::integer from inserted;
$$;

-- ------------------------------------------------------------ health view ---
create or replace view xiro_provider_status as
select name, state, consecutive_failures, cooldown_ms,
       greatest(0, extract(epoch from (retry_after - now())) * 1000)::integer as retry_in_ms,
       total_ok, total_failed, p50_ms, p95_ms, last_error, last_ok_at, updated_at
from provider_health;

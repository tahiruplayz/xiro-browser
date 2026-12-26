-- XIRO Cloud Search — navigational registry, query relaxation, cheaper ranking.
--
-- The first cloud benchmark exposed two things the SQL ranker was missing, both of
-- which the local build already had:
--
--   1. The navigational registry. `google`, `reddit`, `facebook`, `gmail` are not
--      crawlable, so they are not in `pages`. The local build answers them from
--      `search/data/sites.tsv` with an "official site" card that is explicitly not
--      indexed content. Without it, cloud hit@1 for navigational-brand queries was
--      0.17 against the local 0.81.
--   2. Query relaxation. An AND of stemmed terms returns nothing for "power
--      outage lahore" when the page says "power cuts in Lahore". The local ranker
--      retries with any-term matching and flags the answer as relaxed; the cloud
--      returned 78 empty answers out of 257 without it.
--
-- It also makes the ranker cheaper: title and headline vectors are stored columns
-- now, instead of being recomputed per row per query term.

-- --------------------------------------------------------- official sites ---
create table if not exists official_sites (
    id       bigint generated always as identity primary key,
    domain   text not null unique,
    url      text not null,
    title    text not null,
    aliases  text[] not null default '{}',
    category text not null default '',
    blurb    text not null default ''
);
create index if not exists official_sites_aliases_idx on official_sites using gin (aliases);

alter table official_sites enable row level security;
revoke all on official_sites from anon, authenticated;

-- Single-token navigational match, the same rule the Rust registry uses: the
-- token equals an alias, or equals the registrable host.
-- `www.youtube.com` -> `youtube`, so `youtube` resolves without an alias row.
create or replace function reduce_host(host text)
returns text
language sql
immutable
as $$
    select split_part(replace(replace(lower(coalesce(host, '')), 'www.', ''), '.com', ''), '.', 1);
$$;

create or replace function xiro_navigational(q text)
returns table (
    url     text,
    title   text,
    host    text,
    blurb   text,
    matches int
)
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    with probe as (
        select lower(btrim(regexp_replace(coalesce(q, ''), '\s+', ' ', 'g'))) as term
    )
    select s.url,
           s.title,
           s.domain,
           s.blurb,
           case when p.term = reduce_host(s.domain) then 2 else 1 end
    from official_sites s, probe p
    where p.term <> ''
      and (p.term = any (s.aliases) or p.term = reduce_host(s.domain))
    order by 5 desc, length(s.domain) asc
    limit 1;
$$;

-- ------------------------------------------------------- stored vectors ---
-- Generated columns: computed once on write, reused by every query. to_tsvector
-- with an explicit dictionary is immutable, which is what a generated column needs.
alter table pages
    add column if not exists title_vector tsvector
        generated always as (to_tsvector('simple', coalesce(title, ''))) stored;

alter table pages
    add column if not exists headline_vector tsvector
        generated always as (
            to_tsvector('simple', coalesce(title, '') || ' ' || coalesce(description, ''))
        ) stored;

create index if not exists pages_title_vector_idx on pages using gin (title_vector);

-- Any-term variant of the query builder: same stemmer, OR semantics.
create or replace function xiro_tsquery_or(q text)
returns tsquery
language plpgsql
stable
as $$
declare
    terms text[];
    out_q tsquery := null;
    piece tsquery;
    term  text;
begin
    select array_agg(t.stemmed order by t.ord) into terms
    from (
        select xiro_stem(tok) as stemmed, row_number() over () as ord
        from xiro_tokens(q) as tok
        where not xiro_is_stopword(tok)
    ) t;

    if terms is null then
        return null;
    end if;

    foreach term in array terms loop
        piece := to_tsquery('simple', quote_literal(term));
        out_q := case when out_q is null then piece else out_q || piece end;
    end loop;
    return out_q;
end;
$$;

-- ------------------------------------------------------- ranked retrieval ---
-- The previous xiro_search body, with the two fixes: stored vectors for the
-- coverage terms, and an any-term retry when the strict query finds nothing.
create or replace function xiro_rank(
    q_raw       text,
    page_no     integer,
    per_page    integer,
    kind_filter text,
    strict      boolean default true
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
    total        bigint,
    relaxed      boolean
)
language sql
stable
security definer
set search_path = public, pg_temp
as $$
with params as (
    select
        greatest(1, least(coalesce(page_no, 1), 50))           as page_no,
        greatest(1, least(coalesce(per_page, 10), 50))          as per_page,
        coalesce(nullif(btrim(q_raw), ''), '')                  as raw,
        lower(coalesce(nullif(btrim(q_raw), ''), ''))           as raw_lower,
        phraseto_tsquery('simple', coalesce(nullif(btrim(q_raw), ''), '')) as phrase,
        -- strict: every term must match. relaxed: any term may match.
        case when strict
             then xiro_tsquery(q_raw, true)
             else xiro_tsquery_or(q_raw)
        end                                                     as tsq
),
tokens as (
    select t.token
    from params p,
         lateral (select tok as token from xiro_tokens(p.raw_lower) as tok) t
    where not xiro_is_stopword(t.token)
),
token_list as (
    select array_agg(distinct token) as tokens, count(distinct token) as n
    from tokens
),
scored as (
    select
        pg.id, pg.url, pg.title, pg.description, pg.path, pg.kind,
        pg.published_at, pg.word_count,
        d.host, d.score as domain_score,
        (
            10.0 * ts_rank_cd('{0.05,0.1,0.2,1.0}', pg.search_vector,
                              (select tsq from params), 32)
            + 8.0 * coalesce((
                select count(*)::real
                from unnest((select tokens from token_list)) as t(token)
                where pg.title_vector @@ plainto_tsquery('simple', t.token)
              ) / nullif((select n from token_list), 0), 0)
            + case when pg.title_vector @@ (select phrase from params) then 7.0 else 0 end
            + case when (select n from token_list) > 0
                    and pg.title_vector @@ (select tsq from params) then 4.0 else 0 end
            + case when pg.headline_vector @@ (select tsq from params) then 1.5 else 0 end
            + 2.0 * d.score
            + case when (select n from token_list) = 1
                    and (replace(d.host, 'www.', '') like (select raw_lower from params) || '%'
                         or replace(d.host, '.', ' ') like '%' || (select raw_lower from params) || '%')
                   then 5.0 else 0 end
            + case when pg.path ilike '%' || (select raw_lower from params) || '%' then 0.8 else 0 end
            + case when pg.kind = 'news' or pg.published_at is not null
                   then 2.5 * case when pg.published_at is null then 0.0
                        else greatest(0.0, 1.0 - (extract(epoch from (now() - pg.published_at)) / 2592000.0))
                        end
                   else 0 end
            - case when pg.word_count < 60 then 1.2 else 0 end
            - case when length(pg.title) > 110 then 0.5 else 0 end
            - case when length(regexp_replace(pg.title, '[^A-Z]', '', 'g')) > length(pg.title) / 2
                   then 0.7 else 0 end
            + case when (length(pg.path) - length(replace(pg.path, '/', ''))) <= 2 then 0.3 else 0 end
            + case when kind_filter is not null and pg.kind = kind_filter then 2.0 else 0 end
        )::real as score
    from pages pg
    join domains d on d.id = pg.domain_id
    cross join params prm
    where prm.tsq is not null
      and pg.search_vector @@ prm.tsq
      and (kind_filter is null or pg.kind = kind_filter)
),
deduped as (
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
select c.url, c.title,
       left(coalesce(c.description, ''), 240) as snippet,
       c.host, c.kind, c.published_at, c.word_count, c.score,
       count(*) over () as total,
       not strict as relaxed
from chosen c
order by c.score desc, c.url asc
limit (select per_page from params)
offset ((select page_no from params) - 1) * (select per_page from params);
$$;

-- ------------------------------------------------------------ public API ---
-- What the browser calls: registry card first (if the query is navigational),
-- then the ranked index answer. Strict first, relaxed only if strict was empty.
--
-- The return shape gained `relaxed` and `source`, which CREATE OR REPLACE cannot
-- do: drop and recreate, then restore the grants the RLS migration made.
drop function if exists xiro_search(text, integer, integer, text);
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
    total        bigint,
    relaxed      boolean,
    source       text
)
language plpgsql
stable
security definer
set search_path = public, pg_temp
as $$
declare
    v_per_page integer := greatest(1, least(coalesce(per_page, 10), 50));
    v_page     integer := greatest(1, least(coalesce(page_no, 1), 50));
    v_nav      record;
    v_rows     bigint := 0;
    v_total    bigint := 0;
    v_relaxed  boolean := false;
begin
    if coalesce(nullif(btrim(q_raw), ''), '') = '' then
        return;
    end if;

    select * into v_nav from xiro_navigational(q_raw);

    if v_page = 1 and v_nav.url is not null then
        -- The official card is not indexed content and says so: kind 'site',
        -- source 'registry', score pinned above any page.
        return query
            select v_nav.url, v_nav.title, v_nav.blurb, v_nav.host,
                   'site'::text, null::timestamptz, 0, 1000.0::real,
                   1::bigint, false, 'registry'::text;
    end if;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text
        from xiro_rank(q_raw, v_page, v_per_page, kind_filter, true) r;
    get diagnostics v_rows = row_count;
    if v_rows > 0 then
        return;
    end if;

    -- Strict found nothing: retry with any-term matching and say so.
    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text
        from xiro_rank(q_raw, v_page, v_per_page, kind_filter, false) r;
end;
$$;

-- Relaxation needs a cheap existence check to avoid running the ranker twice.
create or replace function xiro_match_count(q text)
returns bigint
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    select count(*) from pages where search_vector @@ xiro_tsquery(q);
$$;

grant execute on function xiro_search(text, integer, integer, text) to anon, authenticated;
grant execute on function xiro_match_count(text) to anon, authenticated;
grant execute on function xiro_navigational(text) to anon, authenticated;
revoke all on function xiro_rank(text, integer, integer, text, boolean) from anon, authenticated;
grant execute on function xiro_rank(text, integer, integer, text, boolean) to service_role;

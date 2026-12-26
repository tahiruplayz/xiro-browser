-- XIRO Cloud Search — the registry card plus the site's own pages, not the card
-- alone.
--
-- The local engine answers a navigational query with the official card at
-- position 1 and then *keeps indexed pages from that same site* below it
-- (search/src/search.rs filters candidates with `site.covers(host)` rather than
-- dropping them). Returning the card alone cost real hits: "bbc news" wanted
-- https://www.bbc.com/news, the cloud card offered https://www.bbc.com/, and the
-- page that matched the label was never in the response.
--
-- This adds the missing tail. The card keeps its pinned score, so nothing about
-- rank 1 changes; what changes is that a reader who wants the news section rather
-- than the homepage can now reach it on the same page of results.

-- The tokens a query actually searches for, so the relaxation rule can ask
-- "is this a multi-word query?" the same way the local parser does.
create or replace function xiro_query_terms(q text)
returns text[]
language sql
stable
as $$
    select coalesce(array_agg(distinct tok), '{}'::text[])
    from (select tok from xiro_tokens(coalesce(q, '')) as tok) t
    where not xiro_is_stopword(t.tok);
$$;

grant execute on function xiro_query_terms(text) to service_role;

-- Parameter is p_host, not host: inside a SQL function a bare name resolves to a
-- column of the FROM clause first, and r.host shadowed the parameter, making the
-- filter `r.host = r.host` — always true. The parity test caught it by finding a
-- geo.tv page listed under a bbc.com card.
drop function if exists xiro_site_pages(text, text, integer);

create or replace function xiro_site_pages(
    p_host      text,
    q_raw       text,
    limit_rows  integer
)
returns table (
    url          text,
    title        text,
    snippet      text,
    host_out     text,
    kind         text,
    published_at timestamptz,
    word_count   integer,
    score        real
)
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    -- registry::covers: the host itself, or a subdomain of it.
    select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
           r.word_count, r.score
    from xiro_rank_bm25(q_raw, 1, greatest(1, least(limit_rows, 20)), null, false) r
    where lower(replace(r.host, 'www.', '')) = lower(replace(p_host, 'www.', ''))
       or lower(replace(r.host, 'www.', '')) like '%.' || lower(replace(coalesce(p_host, ''), 'www.', ''))
    limit greatest(1, limit_rows);
$$;

revoke all on function xiro_site_pages(text, text, integer) from anon, authenticated;
grant execute on function xiro_site_pages(text, text, integer) to service_role;

-- xiro_search_next, now emitting card + same-site pages.
create or replace function xiro_search_next(
    q_raw       text,
    page_no     integer default 1,
    per_page    integer default 10,
    kind_filter text    default null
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
    source       text,
    corrected    text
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
    v_query    text;
    v_fixed    text;
    v_changed  boolean;
begin
    if coalesce(nullif(btrim(q_raw), ''), '') = '' then
        return;
    end if;

    select * into v_nav from xiro_navigational_v2(q_raw);

    if v_page = 1 and v_nav.url is not null then
        return query
            select v_nav.url, v_nav.title, v_nav.blurb, v_nav.host,
                   'site'::text, null::timestamptz, 0, 1000.0::real,
                   1::bigint, false, 'registry'::text, null::text;

        if v_per_page > 1 then
            return query
                select p.url, p.title, p.snippet, p.host_out, p.kind, p.published_at,
                       p.word_count, p.score, 1::bigint, false, 'xiro-index'::text, null::text
                from xiro_site_pages(v_nav.host, q_raw, v_per_page - 1) p;
        end if;
        return;
    end if;

    -- Index first, correction second. The local engine corrects before it
    -- searches, which costs every query an edit-distance pass even when the query
    -- is fine. Here the strict search runs on the query as typed; correction and
    -- relaxation are only paid for when that answer is thin — which is exactly
    -- when a misspelling could be the reason, and the sequence the benchmark
    -- exercises.
    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text,
               null::text
        from xiro_rank_bm25(q_raw, v_page, v_per_page, kind_filter, true) r;
    get diagnostics v_rows = row_count;
    if v_rows >= v_per_page then
        return;
    end if;

    -- Thin or empty: is a word misspelt? Addresses are exempt — "crates.io" is
    -- two tokens to a tokeniser, and correcting them turned a working
    -- navigational lookup into a search for "crates io".
    if position('.' in q_raw) > 0 or position('/' in q_raw) > 0 or position(':' in q_raw) > 0 then
        v_fixed := null;
        v_changed := false;
    else
        select c.corrected, c.changed into v_fixed, v_changed from xiro_correct(q_raw) c;
    end if;
    v_query := case when coalesce(v_changed, false) then v_fixed else q_raw end;

    if coalesce(v_changed, false) then
        return query
            select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
                   r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text, v_fixed
            from xiro_rank_bm25(v_query, v_page, v_per_page, kind_filter, true) r;
        get diagnostics v_rows = row_count;
        if v_rows >= v_per_page then
            return;
        end if;
    end if;

    -- Relax: any term may match. The local engine does this whenever the strict
    -- set is thinner than a page and the query has more than one word
    -- (search/src/search.rs), not only when the set is empty.
    if array_length(xiro_query_terms(v_query), 1) <= 1 then
        return;
    end if;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text,
               case when coalesce(v_changed, false) then v_fixed else null end
        from xiro_rank_bm25(v_query, v_page, v_per_page, kind_filter, false) r;
end;
$$;

revoke all on function xiro_search_next(text, integer, integer, text) from anon, authenticated;
grant execute on function xiro_search_next(text, integer, integer, text) to service_role;


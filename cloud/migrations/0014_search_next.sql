-- XIRO Cloud Search — the round-8 candidate: registry, correction, freshness and
-- bm25, in the same order the local engine applies them.
--
--   1. intent       xiro_intent()   — the local gate: <=4 words, no question word,
--                                     trailing " website" stripped, site: left alone.
--   2. registry     xiro_navigational_v2() — exact alias, exact domain, then a
--                                     bounded Damerau-OSA fuzzy match that
--                                     abstains when two sites are equally close.
--   3. correction   xiro_correct()  — ordinary misspellings, document-frequency
--                                     guarded, prefix-bucketed.
--   4. index        xiro_rank_bm25()— bm25 base + the unchanged boosts, freshness
--                                     as exp(-age/45) and 0.0 when undated.
--   5. relaxed      the same ranker with any-term matching, if strict found
--                                     nothing, flagged as before.
--
-- Column order matches xiro_search() so the API can switch with one word; one
-- column is added at the end — the corrected query, or null when the query was
-- left alone — so a caller can tell the reader what was searched for.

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
        return;
    end if;

    -- Correct only when the query did not resolve as a destination: a brand name
    -- must never be rewritten into an ordinary word. Addresses are exempt too —
    -- "crates.io" is two tokens to a tokeniser, and correcting them turned a
    -- working navigational lookup into a search for "crates io".
    if position('.' in q_raw) > 0 or position('/' in q_raw) > 0 or position(':' in q_raw) > 0 then
        v_fixed := null;
        v_changed := false;
    else
        select c.corrected, c.changed into v_fixed, v_changed from xiro_correct(q_raw) c;
    end if;
    v_query := case when coalesce(v_changed, false) then v_fixed else q_raw end;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text,
               case when coalesce(v_changed, false) then v_fixed else null end
        from xiro_rank_bm25(v_query, v_page, v_per_page, kind_filter, true) r;
    get diagnostics v_rows = row_count;
    if v_rows > 0 then
        return;
    end if;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text,
               case when coalesce(v_changed, false) then v_fixed else null end
        from xiro_rank_bm25(v_query, v_page, v_per_page, kind_filter, false) r;
end;
$$;

-- A control with identical plumbing but the old pieces, so that any measured
-- difference is attributable to one component at a time. Freshness is the only
-- change here: the deployed xiro_search() decays linearly over 30 days, the
-- local engine uses exp(-age/45) and returns 0.0 for an undated page.
create or replace function xiro_search_freshness_only(
    q_raw       text,
    page_no     integer default 1,
    per_page    integer default 10,
    kind_filter text    default null
)
returns table (
    url text, title text, snippet text, host text, kind text,
    published_at timestamptz, word_count integer, score real, total bigint,
    relaxed boolean, source text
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
begin
    if coalesce(nullif(btrim(q_raw), ''), '') = '' then
        return;
    end if;
    select * into v_nav from xiro_navigational(q_raw);
    if v_page = 1 and v_nav.url is not null then
        return query
            select v_nav.url, v_nav.title, v_nav.blurb, v_nav.host,
                   'site'::text, null::timestamptz, 0, 1000.0::real,
                   1::bigint, false, 'registry'::text;
        return;
    end if;
    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text
        from xiro_rank_freshness(q_raw, v_page, v_per_page, kind_filter, true) r;
    get diagnostics v_rows = row_count;
    if v_rows > 0 then
        return;
    end if;
    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text
        from xiro_rank_freshness(q_raw, v_page, v_per_page, kind_filter, false) r;
end;
$$;

revoke all on function xiro_search_next(text, integer, integer, text) from anon, authenticated;
revoke all on function xiro_search_freshness_only(text, integer, integer, text) from anon, authenticated;
grant execute on function xiro_search_next(text, integer, integer, text) to service_role;
grant execute on function xiro_search_freshness_only(text, integer, integer, text) to service_role;

-- XIRO Cloud Search — a bm25 entry point that mirrors xiro_search exactly.
--
-- The API calls xiro_search(), which does three things before any scoring:
--   1. asks xiro_navigational() for a registry card (official site of a brand),
--   2. calls the ranker in strict mode (all query terms must match),
--   3. if strict returns nothing, calls it again in relaxed mode (any term).
--
-- Only step 2 is being replaced by bm25 here. Everything else — the registry
-- card, the relaxed retry, the page/per_page clamps, the source label — stays
-- character for character the same, so a difference in the benchmark is
-- attributable to the ranker and nothing else. The control stays deployed as
-- xiro_search() until the numbers say otherwise.

create or replace function xiro_search_bm25(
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
    end if;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text
        from xiro_rank_bm25(q_raw, v_page, v_per_page, kind_filter, true) r;
    get diagnostics v_rows = row_count;
    if v_rows > 0 then
        return;
    end if;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text
        from xiro_rank_bm25(q_raw, v_page, v_per_page, kind_filter, false) r;
end;
$$;

revoke all on function xiro_search_bm25(text, integer, integer, text) from anon, authenticated;
grant execute on function xiro_search_bm25(text, integer, integer, text) to service_role;

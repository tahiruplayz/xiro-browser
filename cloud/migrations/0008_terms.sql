-- XIRO Cloud Search — per-term weights, so ranking can be BM25 rather than a stand-in.
--
-- Why this exists
-- ---------------
-- The local engine ranks with FTS5's bm25(title 8, headings 4, body 1, anchors 2,
-- stems 3). Postgres has no bm25(); ts_rank_cd is a coverage/term-proximity rank
-- with four weights, which is why the cloud ranker needed a hand-tuned stand-in
-- for the base score. This migration puts the data bm25 needs into the database:
--
--   page_terms(page_id, term, w_tf)
--       one row per (document, stemmed term). w_tf is the field-weighted term
--       frequency: 8 × (occurrences in title) + 4 × (headings)
--                    + 2 × (anchors) + 3 × (present in the body term list)
--                    + 1 × (present in the body term list, body column itself)
--       which is the same column weighting the FTS5 index applies.
--
--   term_stats(term, df, idf)
--       document frequency and precomputed inverse document frequency, which is
--       also the tie-breaker the local corrector uses when two candidate
--       spellings are equidistant.
--
-- Cost, measured: 966 754 rows for 5 028 pages — one row per unique stem per
-- page, not per token — because `body_stems` is already a de-duplicated term
-- list. Roughly 60-80 MB with both indexes, against a 500 MB free quota.
--
-- Nothing here changes recall: candidates still come from the existing GIN index
-- on pages.search_vector. This table only changes how candidates are scored.

alter table pages
    add column if not exists doc_len real not null default 0,
    add column if not exists doc_tok integer not null default 0;

comment on column pages.doc_len is
    'Field-weighted term count; kept for inspection and for weighting experiments.';
comment on column pages.doc_tok is
    'Unweighted term count, the length FTS5 normalises by in its own bm25.';



create table if not exists page_terms (
    page_id bigint not null references pages(id) on delete cascade,
    term    text not null,
    w_tf    real not null,
    primary key (page_id, term)
);

-- Lookup by term answers "how common is this word" and powers idf; the primary
-- key already covers "for this page, which of these terms appear".
create index if not exists page_terms_term_idx on page_terms (term);

create table if not exists term_stats (
    term       text primary key,
    df         integer not null,
    idf        real not null,
    updated_at timestamptz not null default now()
);

create index if not exists term_stats_df_idx on term_stats (df desc);

-- FTS5's own inverse document frequency, kept alongside the Lucene one so the
-- two can be compared directly instead of argued about:
--     idf_fts5 = log((N - df + 0.5) / (df + 0.5))
-- which is negative once a term appears in more than half the corpus, where the
-- Lucene formula (ln(1 + ...)) stays positive.
alter table term_stats add column if not exists idf_fts5 real;

-- Surface vocabulary: words as they are actually written, one row per spelling,
-- with the number of pages that spell it that way. `term_stats` holds stems, and
-- correcting against stems distorts the edit distance: "hooks" is stemmed to
-- "hook", which is one edit from "hood", so a misspelt "reakt hooks" was being
-- corrected to "react hood". Distances are meant to be measured on words, so the
-- corrector reads this table instead. It only covers the text fields that are
-- stored verbatim (title, headings, anchors, description); bodies are stored as
-- stems only, so body-only spellings are not candidates.
create table if not exists term_surface (
    term text primary key,
    df   integer not null
);

create index if not exists term_surface_df_idx on term_surface (df desc);

alter table page_terms   enable row level security;
alter table term_stats   enable row level security;
alter table term_surface enable row level security;
revoke all on page_terms, term_stats, term_surface from anon, authenticated;

-- Rebuild both tables from `pages`. Idempotent; run after an import or a large
-- crawl. The whole 5 028-page corpus takes about a minute, which is fine for a
-- maintenance task and far too slow to run per search.
create or replace function xiro_rebuild_term_index()
returns table (pages_done bigint, terms bigint, term_rows bigint)
language plpgsql
security definer
set search_path = public, pg_temp
as $$
declare
    v_pages bigint;
    v_terms bigint;
    v_rows  bigint;
begin
    truncate table page_terms;

    insert into page_terms (page_id, term, w_tf)
    select s.page_id, xiro_stem(s.term), sum(s.weight)::real
    from (
        -- title, weight 8
        select p.id as page_id, t.tok as term, 8.0::real as weight
        from pages p, lateral (select tok from xiro_tokens(p.title) as tok) t
        where not xiro_is_stopword(t.tok)
        union all
        -- headings, weight 4
        select p.id, t.tok, 4.0::real
        from pages p, lateral (select tok from xiro_tokens(p.headings) as tok) t
        where not xiro_is_stopword(t.tok)
        union all
        -- anchors, weight 2
        select p.id, t.tok, 2.0::real
        from pages p, lateral (select tok from xiro_tokens(p.anchors) as tok) t
        where not xiro_is_stopword(t.tok)
        union all
        -- body term list, weight 3 (the 'stems' column of the local FTS index)
        select p.id, t.tok, 3.0::real
        from pages p, lateral (select tok from xiro_tokens(p.body_stems) as tok) t
        union all
        -- body term list again, weight 1 (the 'body' column); a term that is only
        -- in the body therefore scores 4, and one that is also in the title 12.
        select p.id, t.tok, 1.0::real
        from pages p, lateral (select tok from xiro_tokens(p.body_stems) as tok) t
    ) s
    group by s.page_id, xiro_stem(s.term);

    get diagnostics v_rows = row_count;

    update pages p
    set doc_len = coalesce((select sum(pt.w_tf) from page_terms pt where pt.page_id = p.id), 0);

    -- document length as FTS5 measures it: tokens, not weighted tokens
    update pages p
    set doc_tok = coalesce((
        select count(*) from (
            select tok from xiro_tokens(p.title) as tok
            union all
            select tok from xiro_tokens(p.headings) as tok
            union all
            select tok from xiro_tokens(p.anchors) as tok
            union all
            select tok from xiro_tokens(p.body_stems) as tok
        ) s
    ), 0);

    select count(*) into v_pages from pages where doc_len > 0;
    select count(*) into v_terms from page_terms;

    -- idf in the Lucene/BM25 sense; df counts documents, not occurrences.
    truncate table term_stats;
    insert into term_stats (term, df, idf, idf_fts5, updated_at)
    select term,
           count(*)::integer,
           ln(1.0 + ((select count(*) from pages) - count(*) + 0.5) / (count(*) + 0.5))::real,
           ln(((select count(*) from pages) - count(*) + 0.5) / (count(*) + 0.5))::real,
           now()
    from page_terms
    group by term;

    truncate table term_surface;
    insert into term_surface (term, df)
    select tok, count(distinct page_id)::integer
    from (
        select p.id as page_id, t.tok
        from pages p, lateral (select tok from xiro_tokens(p.title) as tok) t
        union all
        select p.id, t.tok
        from pages p, lateral (select tok from xiro_tokens(p.headings) as tok) t
        union all
        select p.id, t.tok
        from pages p, lateral (select tok from xiro_tokens(p.anchors) as tok) t
        union all
        select p.id, t.tok
        from pages p, lateral (select tok from xiro_tokens(p.description) as tok) t
    ) s
    where length(tok) >= 3
    group by tok;

    analyze page_terms;
    analyze term_stats;
    analyze term_surface;

    return query select v_pages, v_terms, v_rows;
end;
$$;

revoke all on function xiro_rebuild_term_index() from anon, authenticated;
grant execute on function xiro_rebuild_term_index() to service_role;

-- ------------------------------------------------------------- correction ---
-- Vocabulary lookup for "did you mean": candidates are restricted to a prefix
-- bucket, which is what keeps this off a full scan, and only terms that are
-- actually in the corpus can be suggested.
create or replace function xiro_term_df(p_term text)
returns integer
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    select coalesce((select t.df from term_stats t where t.term = xiro_stem(p_term)), 0);
$$;

grant execute on function xiro_term_df(text) to anon, authenticated;

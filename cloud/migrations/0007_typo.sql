-- XIRO Cloud Search — near-miss correction for navigational queries.
--
-- The v2 benchmark isolated the largest remaining gap cleanly: 17 of the 22
-- navigational-typo queries came back empty in the cloud and were answered
-- correctly locally, because the local build corrects a misspelt brand against
-- its vocabulary and registry ("youtue" -> youtube). pg_trgm makes that a
-- two-line addition here rather than a new subsystem.
--
-- Rules, in the same order the Rust code uses them:
--   1. exact alias or host match           -> the site
--   2. otherwise, single token, within a small edit distance of an alias or host
--      (1 edit for 4-5 character tokens, 2 for longer ones) -> the site, and the
--      card says it answered a near miss rather than pretending the query was
--      understood.
--
-- Edit distance rather than trigram similarity: similarity ranked "reditt" closer
-- to "redis" (0.444) than to "reddit" (0.400), which is exactly the wrong answer.
-- Levenshtein gets both right — one edit to reddit, two to redis.

create extension if not exists fuzzystrmatch;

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
    ),
    exact as (
        select s.url, s.title, s.domain as host, s.blurb,
               case when p.term = reduce_host(s.domain) then 2 else 1 end as rank_kind,
               1.0::real as sim
        from official_sites s, probe p
        where p.term <> ''
          and (p.term = any (s.aliases) or p.term = reduce_host(s.domain))
    ),
    near as (
        -- Only for single tokens: "facebok" is a near miss, "facebook login" is a
        -- query the index should answer.
        select s.url, s.title, s.domain as host,
               s.blurb || ' (You typed a near miss; this is the site you meant.)' as blurb,
               0 as rank_kind,
               least(
                   levenshtein_less_equal(p.term, reduce_host(s.domain), 3),
                   coalesce((select min(levenshtein_less_equal(p.term, a, 3))
                             from unnest(s.aliases) as a), 3)
               )::real as sim,
               -- Tie-break: when two candidates are the same edit distance away
               -- ("reditt" is two edits from both "reddit" and "redis"), prefer
               -- the one whose name is the same length as what was typed.
               least(
                   abs(length(reduce_host(s.domain)) - length(p.term)),
                   coalesce((select min(abs(length(a) - length(p.term)))
                             from unnest(s.aliases) as a), 99)
               )::real as len_gap
        from official_sites s, probe p
        where p.term <> ''
          and p.term !~ '\s'
          and length(p.term) >= 4
          and (
              levenshtein_less_equal(p.term, reduce_host(s.domain), 3)
                  <= case when length(p.term) >= 6 then 2 else 1 end
              or exists (
                  select 1 from unnest(s.aliases) as a
                  where length(a) >= 4
                    and levenshtein_less_equal(p.term, a, 3)
                        <= case when length(p.term) >= 6 then 2 else 1 end
              )
          )
          and not exists (select 1 from exact)
    )
    select url, title, host, blurb, rank_kind
    from (
        select url, title, host, blurb, rank_kind, 1 as priority, sim, 0::real as len_gap
        from exact
        union all
        select url, title, host, blurb, rank_kind, 2 as priority, sim, len_gap
        from near
    ) candidates
    -- sim now holds an edit distance: smaller is better.
    order by priority asc, rank_kind desc, sim asc, len_gap asc, length(host) asc
    limit 1;
$$;

grant execute on function xiro_navigational(text) to anon, authenticated;

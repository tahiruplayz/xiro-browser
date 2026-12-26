-- Calibration of the bm25 base score against the ts_rank_cd base it replaces.
--
-- The first bm25 build used a scale of 3.0, chosen because "bm25 lands around
-- 1-9 and the boosts sum to 19". That was a guess, and it was wrong: measured
-- over 18 probe queries, 10·ts_rank_cd peaks at a median of 1.69 while raw bm25
-- peaks at 12.7. At 3.0 the base term was carrying roughly eighteen times the
-- weight the control gave its base term, so the boosts (title coverage, title
-- phrase, registry score) were drowned and ranking got worse, not better.
--
-- The scale below is derived without looking at any labels: take the median,
-- across queries, of (max 10·ts_rank_cd) / (max bm25) over the same candidate
-- set, which is 0.156. That puts bm25 in the same magnitude band the base score
-- occupied before, so the additive boosts keep the influence they had and the
-- comparison between the two base scores is like for like.
--
-- Kept in a table rather than hard-coded so the sensitivity of the result to
-- this one number can be inspected (see docs/XIRO_CLOUD_BENCH.md §6).

create table if not exists xiro_settings (
    key        text primary key,
    value      double precision not null,
    note       text
);

alter table xiro_settings enable row level security;
revoke all on xiro_settings from anon, authenticated;

insert into xiro_settings (key, value, note) values
    ('bm25_scale', 0.156, 'median(max 10*ts_rank_cd)/median(max bm25) over 18 probe queries; label-free')
on conflict (key) do update set value = excluded.value, note = excluded.note;

create or replace function xiro_setting(k text, fallback double precision default 0)
returns double precision
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    select coalesce((select value from xiro_settings where key = k), fallback);
$$;

grant execute on function xiro_setting(text, double precision) to service_role;

-- XIRO Cloud Search — freshness as a named function, so it can be tested on its
-- own rather than inferred from a ranked result.
--
-- The local engine's rule (search/src/search.rs::freshness): exp(-age_days/45),
-- and 0.0 when there is no publication date. The cloud v3 ranker used a linear
-- 30-day decay and gave an undated page full marks. Both of those are wrong
-- against the local engine, and neither is visible in a result list — a page with
-- no date simply looked newer than it was. Naming the rule makes it assertable.

create or replace function xiro_freshness(p_published_at timestamptz)
returns real
language sql
immutable
as $$
    select case
        when p_published_at is null then 0.0::real
        -- A future date is treated as now rather than as infinitely fresh.
        -- The decay is clamped into float4 range first: exp(-large) underflows to
        -- something like 1e-71 for a very old page, and casting that straight to
        -- real raises "out of range for type real" — which failed a whole relaxed
        -- query during testing, not just one score.
        else greatest(1e-9, exp(-(greatest(0, extract(epoch from (now() - p_published_at)) / 86400.0)) / 45.0)::double precision)::real
    end;
$$;

grant execute on function xiro_freshness(timestamptz) to service_role, anon, authenticated;

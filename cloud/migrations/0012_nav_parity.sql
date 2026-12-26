-- XIRO Cloud Search — navigational intent, ported from the local engine.
--
-- The two implementations disagreed on almost every rule, and each disagreement
-- cost recall on the typo queries:
--
--   rule                     local (search/src/registry.rs)   cloud v3
--   -----------------------  -------------------------------  -------------------
--   shortest fuzzy input     >= 5 characters                  >= 4
--   shortest alias           >= 5 characters                  >= 4
--   edit budget              1, or 2 from 10 characters       2 from 6 characters
--   distance metric          Damerau-OSA (transposition = 1)  plain Levenshtein
--   multi-word input         phrase head must match            rejected outright
--   equal distance, 2 sites  ambiguous, match NOTHING          length-gap tie-break
--
-- The last row matters most. v3 resolved "reditt" to redis.io by preferring the
-- candidate whose name length happened to be closer. The local engine refuses to
-- guess when two sites are equally far away, and that abstention is the correct
-- behaviour: a wrong redirect is worse than a normal results page.
--
-- Damerau-OSA is implemented here rather than using fuzzystrmatch, because
-- levenshtein_less_equal counts a transposition as two edits: "reditt" → "reddit"
-- costs 1 locally and 2 in SQL, so a budget of 1 could never match it.
--
-- Intent classification is ported too (search/src/intent.rs::classify): four
-- words at most, no question word, trailing " website"/" official site"/… stripped,
-- "site:" queries left alone, and a 64-character ceiling. Without that gate the
-- registry answers "facebook login" with facebook.com and pre-empts the index.

-- Optimal string alignment distance, with an optional early-out budget.
create or replace function xiro_edit_osa(a text, b text, budget integer default 3)
returns integer
language plpgsql
immutable
as $$
declare
    la integer := length(a);
    lb integer := length(b);
    inf integer := coalesce(budget, 3) + 1;
    prev2 integer[] := array_fill(0, array[lb + 1]);
    prev  integer[] := array_fill(0, array[lb + 1]);
    cur   integer[] := array_fill(0, array[lb + 1]);
    i integer;
    j integer;
    cost integer;
    best integer;
begin
    if a = b then return 0; end if;
    if la = 0 then return lb; end if;
    if lb = 0 then return la; end if;

    for j in 0..lb loop
        prev[j + 1] := j;
    end loop;

    for i in 1..la loop
        cur[1] := i;
        best := i;
        for j in 1..lb loop
            cost := case when substr(a, i, 1) = substr(b, j, 1) then 0 else 1 end;
            cur[j + 1] := least(
                prev[j + 1] + 1,
                cur[j] + 1,
                prev[j] + cost,
                case when i > 1 and j > 1
                      and substr(a, i, 1) = substr(b, j - 1, 1)
                      and substr(a, i - 1, 1) = substr(b, j, 1)
                     then prev2[j - 1] + 1
                     else 2147483647 end
            );
            best := least(best, cur[j + 1]);
        end loop;
        -- Bounded: once an entire row exceeds the budget the answer cannot come
        -- back under it, so stop instead of computing the full matrix.
        if best > coalesce(budget, 3) then
            return inf;
        end if;
        prev2 := prev;
        prev := cur;
    end loop;

    return least(prev[lb + 1], inf);
end;
$$;

-- registry::normalise from search/src/registry.rs.
create or replace function xiro_norm_query(raw text)
returns text
language plpgsql
immutable
as $$
declare
    text_value text;
    prefix text;
    suffixes text[] := array[' website',' site',' homepage',' home page',' official site',
                             ' official website','web site',' app'];
    stripped text;
begin
    text_value := btrim(lower(coalesce(raw, '')));
    text_value := translate(text_value, E'\u201c\u201d"\'''''', ' ');
    foreach prefix in array array['open ','go to ','goto ','visit ','navigate to ','launch ','take me to ','open up ','show me '] loop
        if left(text_value, length(prefix)) = prefix then
            text_value := substr(text_value, length(prefix) + 1);
        end if;
    end loop;
    text_value := btrim(text_value);
    if left(text_value, 4) = 'www.' then
        text_value := substr(text_value, 5);
    end if;
    while position(' .' in text_value) > 0 or position('. ' in text_value) > 0 loop
        text_value := replace(replace(text_value, ' .', '.'), '. ', '.');
    end loop;
    -- trailing registry noise ("github official site" is "github")
    loop
        stripped := btrim(text_value);
        select s into stripped from unnest(suffixes) s
        where right(stripped, length(s)) = s
        limit 1;
        exit when stripped is null;
        text_value := btrim(substr(text_value, 1, length(btrim(text_value)) - length(stripped)));
    end loop;
    return btrim(rtrim(btrim(text_value), '/'));
end;
$$;

-- intent::classify → 'navigational' or 'informational', plus the normalised form.
create or replace function xiro_intent(raw text, out intent text, out cleaned text)
language plpgsql
immutable
as $$
declare
    question_words text[] := array['how','what','why','when','where','which','who',
                                   'tutorial','tutorials','download','install','price',
                                   'review','reviews','vs','best','meaning','login',
                                   'sign in','settings','error','fix'];
    token text;
    words integer;
begin
    intent := 'informational';
    cleaned := xiro_norm_query(raw);
    if cleaned = '' or length(cleaned) > 64 then
        return;
    end if;
    if position('site:' in cleaned) > 0 then
        return;
    end if;
    words := array_length(regexp_split_to_array(cleaned, '\s+'), 1);
    if coalesce(words, 0) > 4 then
        return;
    end if;
    foreach token in array regexp_split_to_array(cleaned, '\s+') loop
        if token = any (question_words) then
            return;
        end if;
    end loop;
    intent := 'navigational';
end;
$$;

-- The registry card: exact alias, exact domain, then a bounded fuzzy match with
-- the local engine's rules, including "two sites equally close → no answer".
create or replace function xiro_navigational_v2(q text)
returns table (
    url      text,
    title    text,
    host     text,
    blurb    text,
    matches  integer,
    matched_by text,
    distance integer
)
language plpgsql
stable
security definer
set search_path = public, pg_temp
as $$
declare
    v_intent text;
    v_term   text;
    words    integer;
    budget   integer;
    phrase_head text := '';
begin
    select i.intent, i.cleaned into v_intent, v_term from xiro_intent(q) i;
    if v_intent <> 'navigational' then
        return;
    end if;

    -- An address typed in full ("crates.io") matches the registry's domain even
    -- though the domain is not one of its aliases; the local engine's by_domain()
    -- does exactly this, and without it "crates.io" fell through to the index and
    -- its misspelling corrector rewrote the address into two ordinary words.
    return query
        select s.url, s.title, s.domain, s.blurb,
               case when v_term = s.domain or v_term = reduce_host(s.domain) then 2 else 1 end,
               case when v_term = s.domain or v_term = reduce_host(s.domain) then 'domain' else 'alias' end,
               0
        from official_sites s
        where v_term = any (s.aliases)
           or v_term = s.domain
           or v_term = reduce_host(s.domain)
        order by 5 desc, length(s.domain)
        limit 1;
    if found then
        return;
    end if;

    if length(v_term) < 5 then
        return;
    end if;
    budget := case when length(v_term) >= 10 then 2 else 1 end;
    if position(' ' in v_term) > 0 then
        phrase_head := split_part(v_term, ' ', 1);
    end if;

    return query
        with candidates as (
            select s.url, s.title, s.domain as host, s.blurb,
                   a.alias,
                   xiro_edit_osa(v_term, a.alias, budget) as dist
            from official_sites s
            cross join lateral unnest(s.aliases) as a(alias)
            where length(a.alias) >= 5
              and (position(' ' in a.alias) > 0) = (position(' ' in v_term) > 0)
              and (phrase_head = '' or split_part(a.alias, ' ', 1) = phrase_head)
        ),
        valid as (
            select * from candidates where dist > 0 and dist <= budget
        ),
        best as (
            select min(dist) as best_distance from valid
        ),
        ranked as (
            -- how many distinct sites sit at the winning distance; the local
            -- engine abstains when more than one does.
            select v.*, b.best_distance,
                   (select count(distinct v2.host) from valid v2
                    where v2.dist = (select best_distance from best)) as hosts_at_distance
            from valid v
            cross join best b
        )
        select r.url, r.title, r.host,
               r.blurb || ' (You typed a near miss; this is the site you meant.)',
               0, 'misspelling', r.dist
        from ranked r
        where r.dist = r.best_distance
          and r.hosts_at_distance = 1     -- equal distance to two sites: abstain
        order by length(r.host)
        limit 1;
end;
$$;

revoke all on function xiro_edit_osa(text, text, integer)  from anon, authenticated;
revoke all on function xiro_navigational_v2(text)          from anon, authenticated;
grant execute on function xiro_edit_osa(text, text, integer) to service_role;
grant execute on function xiro_navigational_v2(text)         to service_role;

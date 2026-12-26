-- XIRO Cloud Search — query correction for ordinary (non-brand) words.
--
-- The registry handles misspelt destinations. Nothing handled a misspelt ordinary
-- word, which is why whole queries returned zero pages: "pyhton tutorial" is a
-- conjunction of a term that exists and a term that does not, and a strict
-- tsquery on a term that does not exist in the corpus matches nothing.
--
-- The rules are ported from search/src/search.rs::correct so the two engines
-- make the same decisions, including when to leave a word alone:
--
--   * leave it alone if the word is already common (document frequency >= 3):
--     a frequent word is not a typo, whatever it looks like;
--   * leave it alone if shorter than 4 characters, or entirely digits;
--   * candidates come from a two-character prefix bucket, falling back to one
--     character — never a full scan of the vocabulary;
--   * reject candidates whose length differs by more than 2, or that are more
--     than 2 edits away, or exactly 2 edits away when the input is under 6
--     characters ("ml" is not a typo of anything);
--   * prefer the closer candidate; on equal distance prefer the more frequent;
--   * only accept if the candidate is at least twice as frequent as what was
--     typed, which is the guard that stops a rare-but-correct word from being
--     "corrected" into a common one.
--
-- Distance is xiro_edit_osa (Damerau-OSA), the same metric the local corrector
-- uses, so transpositions cost one edit in both engines.

create or replace function xiro_correct(raw text)
returns table (corrected text, changed boolean, fixes jsonb)
language plpgsql
stable
security definer
set search_path = public, pg_temp
as $$
declare
    token      text;
    stem       text;
    known      integer;
    prefix     text;
    candidate  text;
    cand_df    integer;
    cand_dist  integer;
    budget     integer;
    pieces     text[] := '{}';
    applied    jsonb := '[]'::jsonb;
    anything   boolean := false;
begin
    for token in
        select tok from xiro_tokens(coalesce(raw, '')) as tok
    loop
        stem := xiro_stem(token);
        -- document frequency of the word as typed, not of its stem: "programing"
        -- is rare even though "program" is common, and that is exactly the kind
        -- of word that should be corrected.
        known := coalesce((select t.df from term_surface t where t.term = token), 0);

        if known >= 3 or length(token) < 4 or token ~ '^[0-9]+$' then
            pieces := pieces || token;
            continue;
        end if;

        budget := case when length(token) >= 6 then 2 else 1 end;
        prefix := left(token, 2);

        select c.term, c.df, c.dist into candidate, cand_df, cand_dist
        from (
            select t.term, t.df,
                   xiro_edit_osa(token, t.term, 2) as dist
            from term_surface t
            where t.term like prefix || '%'
              and length(t.term) between length(token) - 2 and length(token) + 2
              and t.df >= 1
              and t.df > known * 2
        ) c
        where c.dist > 0
          and c.dist <= 2
          and not (c.dist = 2 and length(token) < 6)
        order by c.dist asc, c.df desc, length(c.term) asc
        limit 1;

        if candidate is not null then
            pieces := pieces || candidate;
            applied := applied || jsonb_build_object('from', token, 'to', candidate,
                                                     'distance', cand_dist, 'df', cand_df);
            anything := true;
        else
            pieces := pieces || token;
        end if;
        candidate := null;
        cand_df := null;
        cand_dist := null;
    end loop;

    corrected := array_to_string(pieces, ' ');
    changed := anything;
    fixes := applied;
    return next;
end;
$$;

revoke all on function xiro_correct(text) from anon, authenticated;
grant execute on function xiro_correct(text) to service_role;

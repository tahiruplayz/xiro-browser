-- XIRO Cloud Search — tokenizer, stemmer and query builder (round 8 prototype)
--
-- This is a transcription of search/src/text.rs, not a "close enough" reimplementation:
-- the same suffix stripper, the same stopword list, the same "drop single letters,
-- keep digits" rule. That matters because documents are stemmed at ingest and
-- queries are stemmed at request time — if the two disagreed, recall would drop
-- for exactly the morphological variants the stemmer exists for.
--
-- Implemented in SQL on purpose: one copy of the algorithm, used by the import,
-- the crawler and the search API. A TypeScript copy would be a second thing to
-- keep in step.

create or replace function xiro_is_stopword(word text)
returns boolean
language sql
immutable
as $$
    select word = any (array[
        'a','about','above','after','again','against','all','am','an','and','any','are',
        'as','at','be','because','been','before','being','below','between','both','but',
        'by','can','did','do','does','doing','down','during','each','few','for','from',
        'further','had','has','have','having','he','her','here','hers','herself','him',
        'himself','his','how','i','if','in','into','is','it','its','itself','just','me',
        'more','most','my','myself','no','nor','not','now','of','off','on','once','only',
        'or','other','our','ours','ourselves','out','over','own','same','she','should','so',
        'some','such','than','that','the','their','theirs','them','themselves','then',
        'there','these','they','this','those','through','to','too','under','until','up',
        'very','was','we','were','what','when','where','which','while','who','whom','why',
        'will','with','you','your','yours','yourself','yourselves','s','t','don','won'
    ]);
$$;

-- The suffix stripper from text.rs::stem, rule for rule.
create or replace function xiro_stem(word text)
returns text
language plpgsql
immutable
as $$
declare
    w     text := lower(coalesce(word, ''));
    stem  text;
    suffix text;
begin
    if length(w) < 3 or w !~ '^[a-z]+$' then
        return w;
    end if;

    if length(w) > 6 and right(w, 3) = 'ies' then
        return left(w, length(w) - 3) || 'y';
    end if;

    if length(w) > 4 and right(w, 2) = 'es' then
        stem := left(w, length(w) - 2);
        if stem ~ '(ch|sh|ss|x|z|s)$' then
            return stem;
        end if;
    end if;

    foreach suffix in array array['ing', 'edly', 'ings', 'ed', 'ly', 'er', 'est'] loop
        if length(w) > 4 + length(suffix) and right(w, length(suffix)) = suffix then
            return left(w, length(w) - length(suffix));
        end if;
    end loop;

    if length(w) > 3 and right(w, 1) = 's'
       and right(w, 2) not in ('ss', 'us', 'is') then
        return left(w, length(w) - 1);
    end if;

    return w;
end;
$$;

-- tokenize(): lowercase, split on non-alphanumerics, drop one-character letters.
create or replace function xiro_tokens(input text)
returns setof text
language sql
immutable
as $$
    select token
    from regexp_split_to_table(lower(coalesce(input, '')), '[^[:alnum:]]+') as token
    where token <> ''
      and (length(token) > 1 or token ~ '^[0-9]+$');
$$;

-- content_terms(): stopwords out, stemmed, de-duplicated, order kept. This is what
-- lands in pages.body_stems.
create or replace function xiro_terms(input text)
returns text
language sql
immutable
as $$
    select coalesce(string_agg(term, ' ' order by first_at), '')
    from (
        select xiro_stem(t.token) as term, min(t.ord) as first_at
        from (
            select tok as token, row_number() over () as ord
            from xiro_tokens(input) as tok
        ) t
        where not xiro_is_stopword(t.token)
        group by xiro_stem(t.token)
    ) s;
$$;

-- The query side. Every term becomes a lexeme, and the last one gets a prefix
-- wildcard so "proto" finds "protocol" while the user is still typing — the local
-- build behaves the same way through FTS5 prefix queries.
create or replace function xiro_tsquery(q text, prefix_last boolean default true)
returns tsquery
language plpgsql
stable
as $$
declare
    terms  text[];
    n      integer;
    out_q  tsquery := null;
    i      integer;
    piece  tsquery;
begin
    select array_agg(term order by ord) into terms
    from (
        select xiro_stem(tok) as term, row_number() over () as ord
        from xiro_tokens(q) as tok
        where not xiro_is_stopword(tok)
    ) t;

    if terms is null or array_length(terms, 1) is null then
        -- A query of pure stopwords ("the of and"): fall back to the raw tokens so
        -- it still answers instead of returning nothing.
        select array_agg(tok order by ord) into terms
        from (
            select tok, row_number() over () as ord from xiro_tokens(q) as tok
        ) t;
    end if;

    if terms is null then
        return null;
    end if;

    n := array_length(terms, 1);
    for i in 1..n loop
        if i = n and prefix_last then
            piece := to_tsquery('simple', quote_literal(terms[i]) || ':*');
        else
            piece := to_tsquery('simple', quote_literal(terms[i]));
        end if;
        out_q := case when out_q is null then piece else out_q && piece end;
    end loop;

    return out_q;
end;
$$;

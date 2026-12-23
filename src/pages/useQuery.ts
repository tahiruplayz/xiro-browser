import { useCallback, useEffect, useRef, useState } from "react";
import { query } from "../api";
import type { Query, QueryResults } from "../types";

/** The result of a query, refreshed when `version` changes. */
export function useQuery<Q extends Query>(request: Q, version: unknown): [QueryResults[Q["type"]] | null, () => void] {
  const [data, setData] = useState<QueryResults[Q["type"]] | null>(null);
  const sequence = useRef(0);
  const key = JSON.stringify(request);

  const load = useCallback(() => {
    const current = ++sequence.current;
    query(JSON.parse(key) as Q)
      .then((result) => current === sequence.current && setData(result))
      .catch((e) => console.error(key, e));
  }, [key]);

  useEffect(load, [load, version]);
  return [data, load];
}

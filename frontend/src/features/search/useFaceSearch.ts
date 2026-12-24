import { useEffect, useRef, useState } from "react";
import { useMutation } from "@tanstack/react-query";
import { searchFaceMedia } from "../../api";
import type { MetadataFilters } from "../../search/types";
import type { FaceSearchResponse } from "../../types";

type FaceSearchVariables = {
  filters: MetadataFilters;
  queryFile: File;
  resultLimit: number;
};

/** A response with the edits made since it arrived, tied to the response they belong to. */
type EditedResponse = {
  source: FaceSearchResponse;
  response: FaceSearchResponse;
};

/**
 * The current face search. Face results are not stored in the search history, so deletes and tag
 * edits are layered over the response until the next face search replaces it.
 *
 * Writes finish later than the query they started from. A caller remembers `currentQuery()` when a
 * write starts and compares it when the write ends, to tell whether the user has moved on.
 */
export function useFaceSearch() {
  const activeQuery = useRef<FaceSearchVariables | null>(null);
  const snapshot = useRef<EditedResponse | null>(null);
  const refreshPending = useRef(false);
  const queryNumber = useRef(0);
  const [edits, setEdits] = useState<EditedResponse | null>(null);
  const { data, error, isPending, mutate, reset, variables } = useMutation({
    mutationFn: ({ filters, queryFile, resultLimit }: FaceSearchVariables) =>
      searchFaceMedia(queryFile, resultLimit, filters),
  });
  const response =
    data && edits?.source === data ? edits.response : (data ?? edits?.response ?? null);

  useEffect(() => {
    snapshot.current = response ? { source: data ?? edits?.source ?? response, response } : null;
  }, [response, data, edits?.source]);

  // Clear only after the observer response has committed, so callbacks in the same
  // settlement batch still refresh after tag writes against the previous source.
  useEffect(() => {
    if (!isPending) {
      refreshPending.current = false;
    }
  }, [data, isPending]);

  function search(query: FaceSearchVariables) {
    refreshPending.current = false;
    setEdits(null);
    activeQuery.current = query;
    mutate(query);
  }

  /** Drops the results. */
  function clear() {
    refreshPending.current = false;
    setEdits(null);
    reset();
  }

  /** Marks the current query as left, so writes that started from it no longer count as current. */
  function leaveQuery() {
    queryNumber.current += 1;
    activeQuery.current = null;
    snapshot.current = null;
  }

  function update(updater: (response: FaceSearchResponse) => FaceSearchResponse) {
    const base = snapshot.current;
    if (!base) {
      return;
    }
    setEdits((current) => ({
      source: base.source,
      response: updater(current?.source === base.source ? current.response : base.response),
    }));
  }

  /** Repeats the active query and keeps showing the edited results until it answers. */
  function refresh() {
    const query = activeQuery.current;
    if (!query) {
      return;
    }
    update((current) => current);
    refreshPending.current = true;
    mutate(query);
  }

  return {
    clear,
    currentQuery: () => queryNumber.current,
    error,
    hasResults: Boolean(variables && response),
    isPending,
    leaveQuery,
    refresh,
    refreshing: () => refreshPending.current,
    response,
    search,
    update,
  };
}

import { Button } from "@moritzbrantner/ui";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertCircle, FileImage, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { Message } from "../../components/status-message";
import {
  createSmartAlbum,
  deleteIndexedMedia,
  deleteSmartAlbum,
  fetchSmartAlbumResults,
  fetchSmartAlbums,
  previewSmartAlbum,
  updateIndexedMediaTags,
  updateSmartAlbum,
} from "../../api";
import type { EditableSmartAlbum, SmartAlbum, SmartAlbumResultsResponse } from "../../types";
import { DEFAULT_ALBUM_LIMIT, editableFromAlbum, emptyAlbumDraft } from "./album-draft";
import { AlbumEditor } from "./components/album-editor";
import { AlbumList } from "./components/album-list";
import { AlbumResults } from "./components/album-results";

export function SmartAlbumsPage({
  initialDraft,
  onDraftConsumed,
}: {
  initialDraft: EditableSmartAlbum | null;
  onDraftConsumed: () => void;
}) {
  const queryClient = useQueryClient();
  const [selectedAlbumId, setSelectedAlbumId] = useState<string | null>(null);
  const [draft, setDraft] = useState<EditableSmartAlbum | null>(null);
  const [editingAlbumId, setEditingAlbumId] = useState<string | null>(null);
  const [offset, setOffset] = useState(0);

  const albumsQuery = useQuery({
    queryKey: ["smart-albums"],
    queryFn: fetchSmartAlbums,
  });
  const albums = albumsQuery.data?.albums ?? [];
  const selectedAlbum = albums.find((album) => album.id === selectedAlbumId) ?? albums[0] ?? null;
  const effectiveAlbumId = selectedAlbumId ?? selectedAlbum?.id ?? null;

  // oxlint-disable react/set-state-in-effect -- Preserve the existing one-shot handoff from the externally supplied album draft into the editor session.
  useEffect(() => {
    if (initialDraft) {
      setDraft(initialDraft);
      setEditingAlbumId(null);
      setSelectedAlbumId(null);
      setOffset(0);
      onDraftConsumed();
    }
  }, [initialDraft, onDraftConsumed]);
  // oxlint-enable react/set-state-in-effect

  // oxlint-disable react/set-state-in-effect -- Preserve the existing selection state initialization after asynchronously loaded albums arrive.
  useEffect(() => {
    if (!selectedAlbumId && selectedAlbum) {
      setSelectedAlbumId(selectedAlbum.id);
    }
  }, [selectedAlbum, selectedAlbumId]);
  // oxlint-enable react/set-state-in-effect

  const resultsQuery = useQuery({
    queryKey: ["smart-album-results", effectiveAlbumId, offset, selectedAlbum?.limit],
    queryFn: () => fetchSmartAlbumResults(effectiveAlbumId ?? "", offset, selectedAlbum?.limit),
    enabled: Boolean(effectiveAlbumId && !draft),
  });

  const previewMutation = useMutation({
    mutationFn: (album: EditableSmartAlbum) => previewSmartAlbum(album, offset, album.limit),
  });

  const createMutation = useMutation({
    mutationFn: createSmartAlbum,
    onSuccess: (album) => {
      setDraft(null);
      setEditingAlbumId(null);
      setSelectedAlbumId(album.id);
      setOffset(0);
      // oxlint-disable-next-line typescript/no-floating-promises -- Preserve the existing detached cache refresh after a successful mutation.
      queryClient.invalidateQueries({ queryKey: ["smart-albums"] });
    },
  });

  const updateMutation = useMutation({
    mutationFn: ({ album, id }: { album: EditableSmartAlbum; id: string }) =>
      updateSmartAlbum(id, album),
    onSuccess: (album) => {
      setDraft(null);
      setEditingAlbumId(null);
      setSelectedAlbumId(album.id);
      setOffset(0);
      // oxlint-disable typescript/no-floating-promises -- Preserve the existing detached cache refreshes after a successful mutation.
      queryClient.invalidateQueries({ queryKey: ["smart-albums"] });
      queryClient.invalidateQueries({ queryKey: ["smart-album-results", album.id] });
      // oxlint-enable typescript/no-floating-promises
    },
  });

  const deleteAlbumMutation = useMutation({
    mutationFn: deleteSmartAlbum,
    onSuccess: (_response, id) => {
      if (selectedAlbumId === id) {
        setSelectedAlbumId(null);
      }
      setDraft(null);
      setOffset(0);
      // oxlint-disable-next-line typescript/no-floating-promises -- Preserve the existing detached cache refresh after a successful mutation.
      queryClient.invalidateQueries({ queryKey: ["smart-albums"] });
    },
  });

  const deleteMediaMutation = useMutation({
    mutationFn: deleteIndexedMedia,
    onSuccess: () => invalidateAlbumData(),
  });

  const updateTagsMutation = useMutation({
    mutationFn: updateIndexedMediaTags,
    onSuccess: () => invalidateAlbumData(),
  });

  const activeAlbum = draft ?? (selectedAlbum ? editableFromAlbum(selectedAlbum) : null);
  const response: SmartAlbumResultsResponse | null = draft
    ? (previewMutation.data ?? null)
    : (resultsQuery.data ?? null);
  const loadingResults = draft ? previewMutation.isPending : resultsQuery.isLoading;
  const error = albumsQuery.error ?? resultsQuery.error ?? previewMutation.error;
  const saving = createMutation.isPending || updateMutation.isPending;

  function invalidateAlbumData() {
    // oxlint-disable typescript/no-floating-promises -- Preserve the existing detached cache refresh helper semantics.
    queryClient.invalidateQueries({ queryKey: ["smart-album-results"] });
    queryClient.invalidateQueries({ queryKey: ["health"] });
    queryClient.invalidateQueries({ queryKey: ["inverse-index"] });
    // oxlint-enable typescript/no-floating-promises
  }

  function startNewAlbum() {
    setDraft(emptyAlbumDraft());
    setEditingAlbumId(null);
    setSelectedAlbumId(null);
    setOffset(0);
    previewMutation.reset();
  }

  function selectAlbum(album: SmartAlbum) {
    setSelectedAlbumId(album.id);
    setDraft(null);
    setEditingAlbumId(null);
    setOffset(0);
    previewMutation.reset();
  }

  function editAlbum(album: SmartAlbum) {
    setDraft(editableFromAlbum(album));
    setEditingAlbumId(album.id);
    setSelectedAlbumId(album.id);
    setOffset(0);
    previewMutation.reset();
  }

  function saveDraft() {
    if (!draft) {
      return;
    }
    if (editingAlbumId) {
      updateMutation.mutate({ album: draft, id: editingAlbumId });
      return;
    }
    createMutation.mutate(draft);
  }

  const hasNext = response ? response.offset + response.count < response.total : false;
  const hasPrevious = offset > 0;

  return (
    <section className="grid gap-5 xl:grid-cols-[320px_minmax(0,1fr)]">
      <aside className="h-fit rounded-lg border border-neutral-300 bg-white p-4 shadow-sm">
        <div className="flex items-center justify-between gap-3">
          <h2 className="text-lg font-semibold text-neutral-950">Albums</h2>
          <Button
            className="inline-flex h-9 items-center gap-2 rounded-md px-3 text-sm font-semibold"
            onClick={startNewAlbum}
            type="button"
          >
            <Plus className="size-4" aria-hidden="true" />
            New
          </Button>
        </div>

        <AlbumList
          albums={albums}
          draft={draft}
          editingAlbumId={editingAlbumId}
          loading={albumsQuery.isLoading}
          onSelect={selectAlbum}
          selectedAlbumId={selectedAlbumId}
        />
      </aside>

      <div className="flex min-w-0 flex-col gap-5">
        {error ? (
          <Message icon={<AlertCircle className="size-4" />} text={error.message} tone="error" />
        ) : null}

        {activeAlbum ? (
          <AlbumEditor
            album={activeAlbum}
            canReset={Boolean(draft)}
            editing={Boolean(draft)}
            onChange={setDraft}
            onDelete={
              selectedAlbum && !draft
                ? () => {
                    if (window.confirm(`Delete smart album ${selectedAlbum.name}?`)) {
                      deleteAlbumMutation.mutate(selectedAlbum.id);
                    }
                  }
                : undefined
            }
            onEdit={selectedAlbum && !draft ? () => editAlbum(selectedAlbum) : undefined}
            onPreview={draft ? () => previewMutation.mutate(draft) : undefined}
            onReset={() => {
              setDraft(null);
              setEditingAlbumId(null);
              previewMutation.reset();
            }}
            onSave={draft ? saveDraft : undefined}
            saving={saving}
          />
        ) : (
          <div className="grid min-h-72 place-items-center rounded-lg border border-neutral-300 bg-white p-8 text-center text-sm text-neutral-500 shadow-sm">
            <div className="flex flex-col items-center gap-3">
              <FileImage className="size-8" aria-hidden="true" />
              <span>Create a smart album to browse indexed media by saved criteria.</span>
            </div>
          </div>
        )}

        <AlbumResults
          deletingId={deleteMediaMutation.isPending ? deleteMediaMutation.variables : undefined}
          loading={loadingResults}
          onDelete={(id) => deleteMediaMutation.mutate(id)}
          onNext={() => setOffset(offset + (response?.limit ?? DEFAULT_ALBUM_LIMIT))}
          onPrevious={() =>
            setOffset(Math.max(0, offset - (response?.limit ?? DEFAULT_ALBUM_LIMIT)))
          }
          onUpdateTags={(id, tags) => updateTagsMutation.mutate({ id, tags })}
          response={response}
          showNext={hasNext}
          showPrevious={hasPrevious}
          tagSavingId={updateTagsMutation.isPending ? updateTagsMutation.variables?.id : undefined}
        />
      </div>
    </section>
  );
}

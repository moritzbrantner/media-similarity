import { Loader2 } from "lucide-react";
import { formatHistoryTime } from "../../../jobs/job-utils";
import type { EditableSmartAlbum, SmartAlbum } from "../../../types";
import { DraftAlbumListItem } from "./draft-album-list-item";

export function AlbumList({
  albums,
  draft,
  editingAlbumId,
  loading,
  onSelect,
  selectedAlbumId,
}: {
  albums: SmartAlbum[];
  draft: EditableSmartAlbum | null;
  editingAlbumId: string | null;
  loading: boolean;
  onSelect: (album: SmartAlbum) => void;
  selectedAlbumId: string | null;
}) {
  if (loading) {
    return (
      <div className="mt-4 grid min-h-32 place-items-center text-neutral-600">
        <Loader2 className="size-6 animate-spin" aria-label="Loading albums" />
      </div>
    );
  }

  if (albums.length === 0 && !draft) {
    return (
      <div className="mt-4 rounded-md border border-dashed border-neutral-300 bg-neutral-50 px-3 py-8 text-center text-sm text-neutral-500">
        No smart albums yet.
      </div>
    );
  }

  return (
    <div className="mt-4 flex flex-col gap-2">
      {draft && !editingAlbumId ? <DraftAlbumListItem draft={draft} /> : null}
      {albums.map((album) => (
        <button
          aria-pressed={!draft && selectedAlbumId === album.id}
          className={`rounded-md border px-3 py-2 text-left transition ${
            !draft && selectedAlbumId === album.id
              ? "border-emerald-700 bg-emerald-50"
              : "border-neutral-200 bg-white hover:border-neutral-400 hover:bg-neutral-50"
          }`}
          key={album.id}
          onClick={() => onSelect(album)}
          type="button"
        >
          <span className="block truncate text-sm font-semibold text-neutral-950">
            {album.name}
          </span>
          {album.description ? (
            <span className="mt-1 block truncate text-xs text-neutral-600">
              {album.description}
            </span>
          ) : null}
          <span className="mt-1 block text-xs text-neutral-500">
            Updated {formatHistoryTime(album.updated_at)}
          </span>
        </button>
      ))}
    </div>
  );
}

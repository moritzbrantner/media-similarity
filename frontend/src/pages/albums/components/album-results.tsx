import { Button } from "@moritzbrantner/ui";
import { AlertCircle, Loader2 } from "lucide-react";
import { ResultCard } from "../../../components/results/result-card";
import { Message } from "../../../components/status-message";
import type { SmartAlbumResultsResponse } from "../../../types";

export function AlbumResults({
  deletingId,
  loading,
  onDelete,
  onNext,
  onPrevious,
  onUpdateTags,
  response,
  showNext,
  showPrevious,
  tagSavingId,
}: {
  deletingId?: string;
  loading: boolean;
  onDelete: (id: string) => void;
  onNext: () => void;
  onPrevious: () => void;
  onUpdateTags: (id: string, tags: string[]) => void;
  response: SmartAlbumResultsResponse | null;
  showNext: boolean;
  showPrevious: boolean;
  tagSavingId?: string;
}) {
  if (loading) {
    return (
      <div className="grid min-h-44 place-items-center rounded-lg border border-neutral-300 bg-white">
        <Loader2 className="size-7 animate-spin" aria-label="Loading album results" />
      </div>
    );
  }
  if (!response) {
    return null;
  }
  return (
    <section className="flex flex-col gap-3">
      {response.warnings.length ? (
        <Message
          icon={<AlertCircle className="size-4" />}
          text={response.warnings.join(" ")}
          tone="warn"
        />
      ) : null}
      <div className="flex flex-col gap-2 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h3 className="text-lg font-semibold text-neutral-950">Album Results</h3>
          <p className="text-sm text-neutral-600">
            {response.count} of {response.total} media, {response.duplicate_groups.length} duplicate
            group(s)
          </p>
        </div>
        <div className="flex gap-2">
          <Button disabled={!showPrevious} onClick={onPrevious} variant="outline" type="button">
            Previous
          </Button>
          <Button disabled={!showNext} onClick={onNext} variant="outline" type="button">
            Next
          </Button>
        </div>
      </div>
      {response.results.length === 0 ? (
        <div className="grid min-h-44 place-items-center rounded-lg border border-neutral-300 bg-white p-8 text-center text-sm text-neutral-500">
          No indexed media matched this album.
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-3">
          {response.results.map((result) => (
            <ResultCard
              deleting={deletingId === result.image.id}
              key={result.image.id}
              onDelete={onDelete}
              onUpdateTags={onUpdateTags}
              result={{
                duplicate_group_size: result.duplicate_group_size,
                image: result.image,
                query_scene_index: null,
              }}
              tagSaving={tagSavingId === result.image.id}
            />
          ))}
        </div>
      )}
    </section>
  );
}

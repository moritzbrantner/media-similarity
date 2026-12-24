import { Button } from "@moritzbrantner/ui";
import { AlertCircle, Check, Loader2, Mic2, RotateCw, Users } from "lucide-react";
import { useState } from "react";
import { Message } from "../../components/status-message";
import type { IdentityKind, InverseIndexResponse } from "../../types";
import { RegistryMetric } from "./components/registry-metric";
import { RegistrySection } from "./components/registry-section";
import { registryName, type RegistryIdentity } from "./registry-entry";

export function InverseIndexPage({
  data,
  error,
  loading,
  mergeError,
  mergeErrorIdentity,
  mergingIdentity,
  onMergeIdentity,
  onRefresh,
  onRenameIdentity,
  refreshing,
  renameError,
  renameErrorIdentity,
  renamingIdentity,
}: {
  data: InverseIndexResponse | null;
  error: Error | null;
  loading: boolean;
  mergeError: Error | null;
  mergeErrorIdentity: RegistryIdentity | null;
  mergingIdentity: RegistryIdentity | null;
  onMergeIdentity: (kind: IdentityKind, targetId: string, sourceIds: string[]) => Promise<unknown>;
  onRefresh: () => void;
  onRenameIdentity: (kind: IdentityKind, id: string, label: string) => Promise<unknown>;
  refreshing: boolean;
  renameError: Error | null;
  renameErrorIdentity: RegistryIdentity | null;
  renamingIdentity: RegistryIdentity | null;
}) {
  const [editingIdentity, setEditingIdentity] = useState<RegistryIdentity | null>(null);
  const [mergingEntry, setMergingEntry] = useState<RegistryIdentity | null>(null);
  const [successText, setSuccessText] = useState<string | null>(null);

  if (loading && !data) {
    return (
      <div className="grid min-h-96 place-items-center rounded-lg border border-neutral-300 bg-white text-neutral-600 shadow-sm">
        <Loader2 className="size-7 animate-spin" aria-label="Loading inverse index" />
      </div>
    );
  }

  if (error) {
    return <Message icon={<AlertCircle className="size-4" />} text={error.message} tone="error" />;
  }

  const people = sortPeopleEntries(data?.people ?? []);
  const speakers = sortSpeakerEntries(data?.speakers ?? []);

  return (
    <section className="flex flex-col gap-5">
      <div className="rounded-lg border border-neutral-300 bg-white p-4 shadow-sm">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
          <div className="min-w-0">
            <h2 className="text-lg font-semibold text-neutral-950">Inverse Index</h2>
            <p className="mt-1 text-sm text-neutral-600">
              Key findings grouped by identity with the indexed media locations where they occur.
            </p>
          </div>
          <Button
            variant="outline"
            className="inline-flex h-10 shrink-0 items-center justify-center gap-2 rounded-md border border-neutral-300 bg-white px-3 text-sm font-semibold text-neutral-800 transition hover:border-neutral-500 hover:bg-neutral-50 disabled:cursor-wait disabled:opacity-60"
            disabled={refreshing}
            onClick={onRefresh}
            type="button"
          >
            {refreshing ? (
              <Loader2 className="size-4 animate-spin" aria-hidden="true" />
            ) : (
              <RotateCw className="size-4" aria-hidden="true" />
            )}
            <span>Refresh</span>
          </Button>
        </div>

        <dl className="mt-4 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <RegistryMetric label="Indexed media" value={data?.indexed_media ?? 0} />
          <RegistryMetric label="People" value={people.length} />
          <RegistryMetric label="Speakers" value={speakers.length} />
          <RegistryMetric label="Decode warnings" value={data?.errors.length ?? 0} />
        </dl>
      </div>

      {data?.errors.length ? (
        <Message
          icon={<AlertCircle className="size-4" />}
          text={`${data.errors.length} indexed payload(s) could not be read. The registry shows the remaining media.`}
          tone="warn"
        />
      ) : null}
      {successText ? (
        <Message icon={<Check className="size-4" />} text={successText} tone="ok" />
      ) : null}

      <div className="grid gap-5 xl:grid-cols-2">
        <RegistrySection
          emptyText="No indexed people yet. Enable face analysis, index sources, then refresh this page."
          editingIdentity={editingIdentity}
          entries={people}
          icon={<Users className="size-4 text-neutral-600" aria-hidden="true" />}
          kind="person"
          mergeError={mergeError}
          mergeErrorIdentity={mergeErrorIdentity}
          mergingEntry={mergingEntry}
          mergingIdentity={mergingIdentity}
          onMergeIdentity={onMergeIdentity}
          onSetEditingIdentity={setEditingIdentity}
          onSetMergingEntry={setMergingEntry}
          onSetSuccessText={setSuccessText}
          onRenameIdentity={onRenameIdentity}
          renameError={renameError}
          renameErrorIdentity={renameErrorIdentity}
          renamingIdentity={renamingIdentity}
          title="Depicted People"
        />
        <RegistrySection
          emptyText="No recognized speakers yet. Enable audio analysis, index audio sources, then refresh this page."
          editingIdentity={editingIdentity}
          entries={speakers}
          icon={<Mic2 className="size-4 text-neutral-600" aria-hidden="true" />}
          kind="speaker"
          mergeError={mergeError}
          mergeErrorIdentity={mergeErrorIdentity}
          mergingEntry={mergingEntry}
          mergingIdentity={mergingIdentity}
          onMergeIdentity={onMergeIdentity}
          onSetEditingIdentity={setEditingIdentity}
          onSetMergingEntry={setMergingEntry}
          onSetSuccessText={setSuccessText}
          onRenameIdentity={onRenameIdentity}
          renameError={renameError}
          renameErrorIdentity={renameErrorIdentity}
          renamingIdentity={renamingIdentity}
          title="Recognized Speakers"
        />
      </div>
    </section>
  );
}

function sortPeopleEntries(people: InverseIndexResponse["people"]) {
  return [...people].sort(
    (left, right) =>
      right.media_count - left.media_count ||
      right.face_count - left.face_count ||
      registryName(left).localeCompare(registryName(right), undefined, {
        sensitivity: "base",
      }),
  );
}

function sortSpeakerEntries(speakers: InverseIndexResponse["speakers"]) {
  return [...speakers].sort(
    (left, right) =>
      right.media_count - left.media_count ||
      right.total_seconds - left.total_seconds ||
      registryName(left).localeCompare(registryName(right), undefined, {
        sensitivity: "base",
      }),
  );
}

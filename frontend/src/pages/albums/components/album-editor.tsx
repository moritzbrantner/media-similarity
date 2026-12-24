import { Button, Input, Label, NativeSelect } from "@moritzbrantner/ui";
import { Loader2, Save, Trash2 } from "lucide-react";
import type { ComponentProps } from "react";
import type { AlbumSortMode, EditableSmartAlbum, SmartAlbumCriteria } from "../../../types";
import {
  dateSeconds,
  DEFAULT_ALBUM_LIMIT,
  gpsValue,
  numberOrNull,
  textOrNull,
} from "../album-draft";

export function AlbumEditor({
  album,
  canReset,
  editing,
  onChange,
  onDelete,
  onEdit,
  onPreview,
  onReset,
  onSave,
  saving,
}: {
  album: EditableSmartAlbum;
  canReset: boolean;
  editing: boolean;
  onChange: (album: EditableSmartAlbum) => void;
  onDelete?: () => void;
  onEdit?: () => void;
  onPreview?: () => void;
  onReset: () => void;
  onSave?: () => void;
  saving: boolean;
}) {
  function update<K extends keyof EditableSmartAlbum>(key: K, value: EditableSmartAlbum[K]) {
    onChange({ ...album, [key]: value });
  }
  function updateCriteria<K extends keyof SmartAlbumCriteria>(
    key: K,
    value: SmartAlbumCriteria[K],
  ) {
    update("criteria", { ...album.criteria, [key]: value });
  }

  return (
    <section className="rounded-lg border border-neutral-300 bg-white p-4 shadow-sm">
      <div className="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
        <div className="grid flex-1 gap-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
          <FieldInput
            disabled={!editing}
            id="album-name"
            label="Name"
            onChange={(event) => update("name", event.target.value)}
            value={album.name}
          />
          <FieldInput
            disabled={!editing}
            id="album-description"
            label="Description"
            onChange={(event) => update("description", event.target.value || null)}
            value={album.description ?? ""}
          />
        </div>
        <div className="flex flex-wrap gap-2">
          {onEdit ? (
            <Button
              className="h-9 rounded-md px-3 text-sm font-semibold"
              onClick={onEdit}
              type="button"
            >
              Edit
            </Button>
          ) : null}
          {onPreview ? (
            <Button
              className="h-9 rounded-md px-3 text-sm font-semibold"
              onClick={onPreview}
              type="button"
            >
              Preview
            </Button>
          ) : null}
          {onSave ? (
            <Button
              className="inline-flex h-9 items-center gap-2 rounded-md px-3 text-sm font-semibold"
              disabled={saving}
              onClick={onSave}
              type="button"
            >
              {saving ? <Loader2 className="size-4 animate-spin" /> : <Save className="size-4" />}
              Save
            </Button>
          ) : null}
          {canReset ? (
            <Button
              className="h-9 rounded-md px-3 text-sm font-semibold"
              onClick={onReset}
              variant="outline"
              type="button"
            >
              Reset
            </Button>
          ) : null}
          {onDelete ? (
            <Button
              className="inline-flex h-9 items-center gap-2 rounded-md border-red-300 px-3 text-sm font-semibold text-red-700"
              onClick={onDelete}
              variant="outline"
              type="button"
            >
              <Trash2 className="size-4" />
              Delete
            </Button>
          ) : null}
        </div>
      </div>

      <div className="mt-4 grid gap-3 md:grid-cols-2 xl:grid-cols-4">
        <FieldInput
          disabled={!editing}
          id="album-name-query"
          label="Name or path"
          onChange={(event) => updateCriteria("name_query", textOrNull(event.target.value))}
          value={album.criteria.name_query ?? ""}
        />
        <FieldInput
          disabled={!editing}
          id="album-source-type"
          label="Source type"
          onChange={(event) => updateCriteria("source_type", textOrNull(event.target.value))}
          value={album.criteria.source_type ?? ""}
        />
        <FieldInput
          disabled={!editing}
          id="album-person-id"
          label="Person ID"
          onChange={(event) => updateCriteria("person_id", textOrNull(event.target.value))}
          value={album.criteria.person_id ?? ""}
        />
        <FieldInput
          disabled={!editing}
          id="album-speaker-id"
          label="Speaker ID"
          onChange={(event) => updateCriteria("speaker_id", textOrNull(event.target.value))}
          value={album.criteria.speaker_id ?? ""}
        />
        <FieldInput
          disabled={!editing}
          id="album-text-query"
          label="Text in media"
          onChange={(event) => updateCriteria("text_query", textOrNull(event.target.value))}
          value={album.criteria.text_query ?? ""}
        />
        <FieldInput
          disabled={!editing}
          id="album-camera-query"
          label="Camera/lens"
          onChange={(event) => updateCriteria("camera_query", textOrNull(event.target.value))}
          value={album.criteria.camera_query ?? ""}
        />
        <FieldInput
          disabled={!editing}
          id="album-keyword-query"
          label="Keyword or tag"
          onChange={(event) => updateCriteria("keyword_query", textOrNull(event.target.value))}
          value={album.criteria.keyword_query ?? ""}
        />
        <FieldSelect
          disabled={!editing}
          id="album-media-kind"
          label="Media type"
          onChange={(event) =>
            updateCriteria(
              "media_kind",
              textOrNull(event.target.value) as SmartAlbumCriteria["media_kind"],
            )
          }
          value={album.criteria.media_kind ?? "all"}
        >
          <option value="all">All media</option>
          <option value="static_image">Images only</option>
          <option value="animated_gif">GIFs only</option>
          <option value="video_scene">Video scenes only</option>
          <option value="audio">Audio only</option>
          <option value="pdf_document">PDF documents only</option>
          <option value="pdf_page">PDF pages only</option>
        </FieldSelect>
        <FieldSelect
          disabled={!editing}
          id="album-has-gps"
          label="GPS metadata"
          onChange={(event) => updateCriteria("has_gps", gpsValue(event.target.value))}
          value={gpsLabel(album.criteria.has_gps)}
        >
          <option value="all">Any GPS metadata</option>
          <option value="yes">Has GPS</option>
          <option value="no">No GPS</option>
        </FieldSelect>
        <FieldSelect
          disabled={!editing}
          id="album-duplicate-status"
          label="Duplicate status"
          onChange={(event) =>
            updateCriteria(
              "duplicate_status",
              event.target.value as SmartAlbumCriteria["duplicate_status"],
            )
          }
          value={album.criteria.duplicate_status}
        >
          <option value="all">All media</option>
          <option value="only">Duplicate groups only</option>
          <option value="exclude">Exclude duplicate groups</option>
        </FieldSelect>
        <FieldSelect
          disabled={!editing}
          id="album-orientation"
          label="Orientation"
          onChange={(event) =>
            updateCriteria(
              "orientation",
              textOrNull(event.target.value) as SmartAlbumCriteria["orientation"],
            )
          }
          value={album.criteria.orientation ?? "all"}
        >
          <option value="all">Any orientation</option>
          <option value="landscape">Landscape</option>
          <option value="portrait">Portrait</option>
          <option value="square">Square</option>
        </FieldSelect>
        <FieldSelect
          disabled={!editing}
          id="album-sort"
          label="Sort"
          onChange={(event) => update("sort", event.target.value as AlbumSortMode)}
          value={album.sort}
        >
          <option value="modified_newest">Newest modified</option>
          <option value="captured_newest">Newest captured</option>
          <option value="filename">Filename</option>
          <option value="size_largest">Largest file</option>
          <option value="duplicate_group_size">Duplicate group size</option>
        </FieldSelect>
        <NumberField
          disabled={!editing}
          id="album-limit"
          label="Limit"
          max={500}
          min={1}
          onChange={(value) => update("limit", value ?? DEFAULT_ALBUM_LIMIT)}
          value={album.limit}
        />
        <DateField
          disabled={!editing}
          id="album-modified-from"
          label="Modified after"
          onChange={(value) => updateCriteria("modified_from", value)}
          value={album.criteria.modified_from}
        />
        <DateField
          disabled={!editing}
          id="album-modified-to"
          label="Modified before"
          onChange={(value) => updateCriteria("modified_to", value)}
          value={album.criteria.modified_to}
          endOfDay
        />
        <DateField
          disabled={!editing}
          id="album-captured-from"
          label="Captured after"
          onChange={(value) => updateCriteria("captured_from", value)}
          value={album.criteria.captured_from}
        />
        <DateField
          disabled={!editing}
          id="album-captured-to"
          label="Captured before"
          onChange={(value) => updateCriteria("captured_to", value)}
          value={album.criteria.captured_to}
          endOfDay
        />
        <NumberField
          disabled={!editing}
          id="album-min-width"
          label="Minimum width"
          onChange={(value) => updateCriteria("min_width", value)}
          value={album.criteria.min_width}
        />
        <NumberField
          disabled={!editing}
          id="album-max-width"
          label="Maximum width"
          onChange={(value) => updateCriteria("max_width", value)}
          value={album.criteria.max_width}
        />
        <NumberField
          disabled={!editing}
          id="album-min-height"
          label="Minimum height"
          onChange={(value) => updateCriteria("min_height", value)}
          value={album.criteria.min_height}
        />
        <NumberField
          disabled={!editing}
          id="album-max-height"
          label="Maximum height"
          onChange={(value) => updateCriteria("max_height", value)}
          value={album.criteria.max_height}
        />
        <NumberField
          disabled={!editing}
          id="album-min-size"
          label="Min file size (MB)"
          onChange={(value) =>
            updateCriteria(
              "min_size_bytes",
              value === null ? null : Math.round(value * 1024 * 1024),
            )
          }
          step="0.1"
          value={bytesToMegabytes(album.criteria.min_size_bytes)}
        />
        <NumberField
          disabled={!editing}
          id="album-max-size"
          label="Max file size (MB)"
          onChange={(value) =>
            updateCriteria(
              "max_size_bytes",
              value === null ? null : Math.round(value * 1024 * 1024),
            )
          }
          step="0.1"
          value={bytesToMegabytes(album.criteria.max_size_bytes)}
        />
      </div>
    </section>
  );
}

function FieldInput({ id, label, ...props }: ComponentProps<typeof Input> & { label: string }) {
  return (
    <div>
      <Label className="text-xs font-semibold text-neutral-700" htmlFor={id}>
        {label}
      </Label>
      <Input
        id={id}
        className="mt-1 h-9 w-full rounded-md border border-neutral-300 bg-white px-2 text-sm"
        {...props}
      />
    </div>
  );
}

function FieldSelect({
  children,
  id,
  label,
  ...props
}: ComponentProps<typeof NativeSelect> & { label: string }) {
  return (
    <div>
      <Label className="text-xs font-semibold text-neutral-700" htmlFor={id}>
        {label}
      </Label>
      <NativeSelect id={id} className="mt-1 w-full" {...props}>
        {children}
      </NativeSelect>
    </div>
  );
}

function NumberField({
  onChange,
  value,
  ...props
}: Omit<ComponentProps<typeof Input>, "onChange" | "value"> & {
  label: string;
  onChange: (value: number | null) => void;
  value: number | null;
}) {
  return (
    <FieldInput
      {...props}
      onChange={(event) => onChange(numberOrNull(event.target.value))}
      type="number"
      value={value ?? ""}
    />
  );
}

function DateField({
  endOfDay = false,
  onChange,
  value,
  ...props
}: Omit<ComponentProps<typeof Input>, "onChange" | "type" | "value"> & {
  endOfDay?: boolean;
  label: string;
  onChange: (value: number | null) => void;
  value: number | null;
}) {
  return (
    <FieldInput
      {...props}
      onChange={(event) => onChange(dateSeconds(event.target.value, endOfDay))}
      type="date"
      value={dateInputValue(value)}
    />
  );
}

function gpsLabel(value: boolean | null) {
  if (value === true) {
    return "yes";
  }
  if (value === false) {
    return "no";
  }
  return "all";
}

function bytesToMegabytes(value: number | null) {
  return value === null ? null : Math.round((value / 1024 / 1024) * 10) / 10;
}

function dateInputValue(value: number | null) {
  if (value === null) {
    return "";
  }
  return new Date(value * 1000).toISOString().slice(0, 10);
}

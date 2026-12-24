import type { MetadataFilters, ResultSortMode } from "../../search/types";
import type {
  AlbumSortMode,
  EditableSmartAlbum,
  SmartAlbum,
  SmartAlbumCriteria,
} from "../../types";

export const DEFAULT_ALBUM_LIMIT = 60;

const DEFAULT_CRITERIA: SmartAlbumCriteria = {
  camera_query: null,
  captured_from: null,
  captured_to: null,
  duplicate_status: "all",
  has_gps: null,
  keyword_query: null,
  max_height: null,
  max_size_bytes: null,
  max_width: null,
  media_kind: null,
  min_height: null,
  min_size_bytes: null,
  min_width: null,
  modified_from: null,
  modified_to: null,
  name_query: null,
  orientation: null,
  person_id: null,
  source_type: null,
  speaker_id: null,
  text_query: null,
};

export function emptyAlbumDraft(): EditableSmartAlbum {
  return {
    criteria: DEFAULT_CRITERIA,
    description: null,
    limit: DEFAULT_ALBUM_LIMIT,
    name: "New album",
    sort: "modified_newest",
  };
}

export function editableFromAlbum(album: SmartAlbum): EditableSmartAlbum {
  return {
    criteria: { ...DEFAULT_CRITERIA, ...album.criteria },
    description: album.description,
    limit: album.limit,
    name: album.name,
    sort: album.sort,
  };
}

export function smartAlbumDraftFromSearch({
  filters,
  limit,
  ocrTextQuery,
  sortMode,
}: {
  filters: MetadataFilters;
  limit: number;
  ocrTextQuery: string;
  sortMode: ResultSortMode;
}): EditableSmartAlbum {
  return {
    criteria: {
      ...DEFAULT_CRITERIA,
      camera_query: textOrNull(filters.cameraQuery),
      captured_from: dateSeconds(filters.captureDateFrom, false),
      captured_to: dateSeconds(filters.captureDateTo, true),
      duplicate_status: duplicateStatus(filters.nearDuplicate),
      has_gps: gpsValue(filters.hasGps),
      keyword_query: textOrNull(filters.keywordQuery),
      max_height: numberOrNull(filters.maxHeight),
      max_size_bytes:
        numberOrNull(filters.maxSizeMb) === null
          ? null
          : Math.round((numberOrNull(filters.maxSizeMb) ?? 0) * 1024 * 1024),
      max_width: numberOrNull(filters.maxWidth),
      media_kind: filters.mediaKind === "all" ? null : filters.mediaKind,
      min_height: numberOrNull(filters.minHeight),
      min_size_bytes:
        numberOrNull(filters.minSizeMb) === null
          ? null
          : Math.round((numberOrNull(filters.minSizeMb) ?? 0) * 1024 * 1024),
      min_width: numberOrNull(filters.minWidth),
      modified_from: dateSeconds(filters.dateFrom, false),
      modified_to: dateSeconds(filters.dateTo, true),
      name_query: textOrNull(filters.nameQuery),
      orientation: filters.orientation === "all" ? null : filters.orientation,
      person_id: textOrNull(filters.personId),
      source_type: filters.sourceType === "all" ? null : textOrNull(filters.sourceType),
      speaker_id: null,
      text_query: textOrNull(ocrTextQuery),
    },
    description: null,
    limit,
    name: "Saved search album",
    sort: albumSortFromSearch(sortMode),
  };
}

function albumSortFromSearch(sortMode: ResultSortMode): AlbumSortMode {
  if (
    sortMode === "captured_newest" ||
    sortMode === "filename" ||
    sortMode === "modified_newest" ||
    sortMode === "size_largest"
  ) {
    return sortMode;
  }
  return "modified_newest";
}

export function textOrNull(value: string) {
  const normalized = value.trim();
  return normalized || null;
}

export function gpsValue(value: string) {
  if (value === "yes") {
    return true;
  }
  if (value === "no") {
    return false;
  }
  return null;
}

export function numberOrNull(value: string) {
  const parsed = Number(value);
  return Number.isFinite(parsed) && parsed >= 0 ? parsed : null;
}

export function dateSeconds(value: string, endOfDay: boolean) {
  if (!value) {
    return null;
  }
  const date = new Date(`${value}T00:00:00`);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  if (endOfDay) {
    date.setDate(date.getDate() + 1);
    date.setMilliseconds(date.getMilliseconds() - 1);
  }
  return date.getTime() / 1000;
}

function duplicateStatus(value: string): SmartAlbumCriteria["duplicate_status"] {
  if (value === "only" || value === "exclude") {
    return value;
  }
  return "all";
}

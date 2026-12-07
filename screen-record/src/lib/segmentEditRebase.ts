import type { VideoSegment } from '@/types/video';
import { normalizeSubtitleTrackState } from '@/lib/subtitleTracks';

type Item = { id: string };
type Fields = Record<string, unknown>;

const isFields = (value: unknown): value is Fields =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const isItemList = (value: unknown): value is Item[] =>
  Array.isArray(value) && value.every((entry) => isFields(entry) && typeof entry.id === 'string');

/**
 * Three-way merge of one user edit. Editors update immutably, so anything the
 * user left untouched keeps the reference it had in `base`. Those parts follow
 * `current`, which may include a concurrent change such as a caption result or
 * an earlier edit from the same gesture. Everything the user changed is kept,
 * and on a direct conflict the user's edit wins.
 */
function merge(base: unknown, edited: unknown, current: unknown): unknown {
  if (edited === base) return current;
  if (current === base) return edited;
  if (isItemList(base) && isItemList(edited) && isItemList(current)) {
    return mergeItems(base, edited, current);
  }
  if (isFields(base) && isFields(edited) && isFields(current)) {
    const merged: Fields = { ...current };
    for (const key of new Set([...Object.keys(base), ...Object.keys(edited)])) {
      if (!(key in edited)) delete merged[key];
      else merged[key] = merge(base[key], edited[key], current[key]);
    }
    return merged;
  }
  return edited;
}

/** Items are matched by id; the user's deletions and additions win. */
function mergeItems(base: Item[], edited: Item[], current: Item[]): Item[] {
  const baseById = new Map(base.map((item) => [item.id, item]));
  const editedById = new Map(edited.map((item) => [item.id, item]));
  const merged: Item[] = [];
  for (const item of current) {
    const before = baseById.get(item.id);
    const after = editedById.get(item.id);
    if (before && !after) continue;
    merged.push(after ? merge(before ?? item, after, item) as Item : item);
  }
  // Items the user added go after their nearest preceding neighbour in their edit.
  edited.forEach((item, index) => {
    if (baseById.has(item.id) || merged.some((entry) => entry.id === item.id)) return;
    const previous = edited.slice(0, index).reverse()
      .map((entry) => merged.findIndex((candidate) => candidate.id === entry.id))
      .find((position) => position >= 0);
    merged.splice(previous === undefined ? 0 : previous + 1, 0, item);
  });
  return merged;
}

/** Re-apply what changed from `base` to `edited` on top of `current`. */
export function rebaseSegmentEdit(base: VideoSegment, edited: VideoSegment, current: VideoSegment): VideoSegment {
  const rebased = merge(base, edited, current) as VideoSegment;
  // The active subtitle list mirrors the tracks; derive it again from the merged tracks.
  return edited.subtitleTracks !== base.subtitleTracks && rebased.subtitleTracks
    ? normalizeSubtitleTrackState(rebased)
    : rebased;
}

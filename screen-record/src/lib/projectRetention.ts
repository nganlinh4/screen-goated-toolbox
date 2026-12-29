import { isAudioImportWriteAllowed } from "./audioImportWriteFence";
import {
  PROJECTS_STORE, buildCompositionAssetKey, requestResult, type StoredProjectRecord,
} from "./projectStorage";

type Policy = { limit: number; includeRecordings: boolean };
type Version = Pick<StoredProjectRecord, "id" | "createdAt" | "lastModified">;

export function normalizeProjectLimit(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.min(100, Math.max(10, Math.round(value)))
    : 50;
}

function policy(limit: unknown, includeRecordings: unknown): Policy {
  const value = normalizeProjectLimit(limit);
  return { limit: value, includeRecordings: value === limit && includeRecordings === true };
}

function matchesTarget(row: Version | undefined, target: Version) {
  return row?.id === target.id && Number.isFinite(row.createdAt) && Number.isFinite(row.lastModified)
    && row.createdAt === target.createdAt && row.lastModified === target.lastModified;
}

function hasMediaPaths(project: StoredProjectRecord): boolean {
  if (project.rawVideoPath || project.rawMicAudioPath || project.rawWebcamVideoPath) return true;
  if ([...(project.composition?.audioSegments ?? []), ...(project.composition?.narrationSegments ?? [])]
    .some((segment) => segment.rawAudioPath)) return true;
  return [...(project.composition?.clips ?? []), ...(project.composition?.retainedRemovedClips ?? [])]
    .some((clip) => clip.rawVideoPath || clip.rawMicAudioPath || clip.rawWebcamVideoPath);
}

// Count, version, and blob keys must still match inside the deletion transaction.
// Checking keys avoids decoding video blobs, even when there are many protected projects.
export async function canPrune(
  transaction: IDBTransaction, project: StoredProjectRecord, saved: Policy,
): Promise<boolean> {
  const store = transaction.objectStore(PROJECTS_STORE);
  const [row, count] = await Promise.all([
    requestResult<StoredProjectRecord | undefined>(store.get(project.id)), requestResult(store.count()),
  ]);
  if (!row || count <= saved.limit || !matchesTarget(row, project)) return false;
  if (saved.includeRecordings) return true;
  if (hasMediaPaths(row)) return false;
  const check = (name: string, key: string) => requestResult(transaction.objectStore(name).getKey(key));
  const keys = ["videos", "audio", "mic_audio", "webcam_videos"].map(name => check(name, row.id));
  for (const clip of [...(row.composition?.clips ?? []), ...(row.composition?.retainedRemovedClips ?? [])]) {
    if (clip.role === "root") continue;
    const key = buildCompositionAssetKey(row.id, clip.id);
    for (const name of ["composition_videos", "composition_audio", "composition_mic_audio", "composition_webcam_videos"]) {
      keys.push(check(name, key));
    }
  }
  return (await Promise.all(keys)).every(key => key === undefined);
}

export type Removal = {
  policy: Policy;
  target: StoredProjectRecord;
  allowed: () => boolean;
  onInvalidated: (abort: () => void) => () => void;
};

/** Only one background removal runs at a time. Opening a project, starting
 * an import or changing the policy can still interrupt that transaction. */
export class ProjectRetention {
  current = policy((window as any).__SR_INITIAL_PROJECT_LIMIT__, (window as any).__SR_INCLUDE_RECORDED_PROJECTS__);
  private active: string | null = null;
  private readonly holds = new Map<string, number>();
  private pending: { id: string; abort: () => void } | null = null;

  update(limit: number, includeRecordings: boolean) {
    const next = policy(limit, includeRecordings);
    if (next.limit !== limit || (next.limit === this.current.limit
      && next.includeRecordings === this.current.includeRecordings)) return false;
    this.current = next;
    this.pending?.abort();
    return true;
  }

  setActive(id: string | null) {
    this.active = id;
    if (this.pending?.id === id) this.pending.abort();
  }

  hold(id: string) {
    this.holds.set(id, (this.holds.get(id) ?? 0) + 1);
    if (this.pending?.id === id) this.pending.abort();
    return () => {
      const remaining = (this.holds.get(id) ?? 1) - 1;
      if (remaining) this.holds.set(id, remaining);
      else this.holds.delete(id);
    };
  }

  removal(saved: Policy, target: StoredProjectRecord): Removal | null {
    const { id } = target;
    let cancelled = false;
    const allowed = () => !cancelled && this.current === saved && id !== this.active
      && !this.holds.has(id) && isAudioImportWriteAllowed(id);
    if (!allowed() || (!saved.includeRecordings && hasMediaPaths(target))) return null;
    return {
      policy: saved, target, allowed,
      onInvalidated: (abort) => {
        this.pending = { id, abort: () => { cancelled = true; abort(); } };
        return () => { this.pending = null; };
      },
    };
  }
}

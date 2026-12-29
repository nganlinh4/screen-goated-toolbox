import { invoke } from "@/lib/ipc";
import { ownedSnapshotClipMediaPaths, SNAPSHOT_CLIP_MEDIA_PATH_KEYS } from "@/lib/mediaServer";
import type { StoredProjectRecord } from "@/lib/projectStorage";
import { notifyUserError } from "@/lib/userNotifications";

function mediaPaths(project: StoredProjectRecord, ownedOnly: boolean): string[] {
  const root = [
    project.rawVideoPath, project.rawWebcamVideoPath, project.rawMicAudioPath,
    ...(project.composition?.audioSegments ?? []).map((segment) => segment.rawAudioPath),
    ...(project.composition?.narrationSegments ?? []).map((segment) => segment.rawAudioPath),
  ];
  const clips = [
    ...(project.composition?.clips ?? []),
    ...(project.composition?.retainedRemovedClips ?? []),
  ];
  const paths = [...root];
  for (const clip of clips) {
    if (!ownedOnly) paths.push(...SNAPSHOT_CLIP_MEDIA_PATH_KEYS.map((key) => clip[key]));
    else if (clip.role === "snapshot") paths.push(...ownedSnapshotClipMediaPaths(clip, root));
  }
  return paths.filter((path): path is string => Boolean(path));
}

function pathKey(path: string) {
  return path.replace(/\\/g, "/").replace(/^\/\/\?\//, "").toLowerCase();
}

/** The host still enforces managed roots. Never unlink a path another project uses. */
export async function deleteProjectFiles(deleted: StoredProjectRecord | StoredProjectRecord[], retained: StoredProjectRecord[]) {
  const projects = Array.isArray(deleted) ? deleted : [deleted];
  const protectedPaths = new Set(retained.flatMap((item) => mediaPaths(item, false)).map(pathKey));
  let failure: unknown;
  for (const path of projects.flatMap(project => mediaPaths(project, true))) {
    const key = pathKey(path);
    if (protectedPaths.has(key)) continue;
    protectedPaths.add(key);
    try {
      await invoke("delete_file", { path });
    } catch (error) {
      failure = error;
    }
  }
  if (failure) notifyUserError("projectMediaDeleteFailed", failure);
}

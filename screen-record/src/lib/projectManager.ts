import type { Project, ProjectComposition } from "@/types/video";
import { canPrune, ProjectRetention, type Removal } from "@/lib/projectRetention";
import { notifyUserError } from "@/lib/userNotifications";
export { normalizeProjectLimit } from "@/lib/projectRetention";
import { deleteProjectFiles } from "@/lib/projectFileCleanup";
import { forgetStoredProjectMedia, omitUnchangedProjectMedia, rememberStoredProjectMedia } from "@/lib/projectStoredMedia";
import { assertAudioImportWriteAllowed, audioProjectWriteGuard, isAudioImportWriteAllowed, markAudioImportCommitted, subscribeAudioImportWriteInvalidation, type AudioImportWriteFence } from './audioImportWriteFence';
import {
  APP_META_STORE,
  buildCompositionAssetKey,
  idbDelete,
  idbCreateProjectBundle,
  idbDeleteCompositionAssetBundle,
  idbDeleteProjectBundle,
  idbGet,
  idbCount,
  idbGetAll,
  idbPut,
  idbUpdateProjectBundle,
  idbUpdateProjectWithCompositionAssetBundle,
  idbWriteCompositionAssetBundle,
  isTimelineOnlyProject,
  LEGACY_PROJECTS_KEY,
  PROJECT_MIGRATION_KEY,
  PROJECT_SWITCH_DEBUG,
  PROJECTS_STORE,
  sortProjectsByDisplayOrder,
  summarizeProjectUpdate,
  summarizeStoredProject,
  type StoredProjectRecord,
} from "@/lib/projectStorage";
import {
  ProjectWriteCoordinator,
  type ProjectWriteIntent,
} from "@/lib/projectWriteCoordinator";
import {
  collectProjectCustomBackgroundUrls,
  normalizeProjectName,
} from "@/lib/projectMetadata";

class ProjectManager {
  private readonly retention = new ProjectRetention();
  private migrationPromise: Promise<void> | null = null;
  private readonly writes = new ProjectWriteCoordinator();
  private pruning: Promise<void> = Promise.resolve();

  setActiveProjectId(projectId: string | null): void {
    this.retention.setActive(projectId);
  }

  holdProject(id: string) {
    return this.retention.hold(id);
  }

  createEditorWriteIntent(projectId: string): ProjectWriteIntent {
    return this.writes.createEditorIntent(projectId);
  }

  invalidateEditorWrites(projectId: string): void {
    this.writes.invalidateEditorIntents(projectId);
  }

  isEditorWriteIntentLatest(intent: ProjectWriteIntent): boolean {
    return this.writes.isLatest(intent);
  }

  async applyHostLimit(limit: number, includeRecordings = false): Promise<void> {
    if (!this.retention.update(limit, includeRecordings)) return;
    // Initial migration also enforces the current limit.
    const initialScan = !this.migrationPromise;
    await this.ensureProjectStoreReady();
    if (!initialScan) await this.pruneProjects();
    window.dispatchEvent(new Event("sr-project-retention-changed"));
  }

  async getManagedCustomBackgroundUrls(): Promise<string[]> {
    await this.ensureProjectStoreReady();
    const projects = await this.getProjectRecords();
    const urls = collectProjectCustomBackgroundUrls(projects);
    const compositionUrls = await idbGetAll<string>("composition_custom_backgrounds");
    return [...new Set([...urls, ...compositionUrls].filter(Boolean))];
  }

  async saveProject(
    project: Omit<Project, "id" | "createdAt" | "lastModified">,
    recordingId?: string,
  ): Promise<Project> {
    await this.ensureProjectStoreReady();

    if (recordingId && !/^[0-9a-f]{32}$/.test(recordingId)) {
      throw new Error("Invalid recording identity");
    }
    const id = recordingId ? `recording-${recordingId}` : crypto.randomUUID();
    const existing = recordingId ? await this.loadProjectRecord(id) : null;
    if (existing) {
      if (!project.rawVideoPath || existing.rawVideoPath !== project.rawVideoPath) {
        throw new Error("Recording identity belongs to another project");
      }
      return existing;
    }

    const newProject: Project = {
      ...project,
      id,
      createdAt: Date.now(),
      lastModified: Date.now(),
    };

    try {
      await idbCreateProjectBundle(newProject, Boolean(recordingId));
      rememberStoredProjectMedia(id, newProject);
    } catch (error) {
      const prior = recordingId ? await this.loadProjectRecord(id) : null;
      if (!prior || !project.rawVideoPath || prior.rawVideoPath !== project.rawVideoPath) throw error;
      return prior;
    }
    await this.pruneProjects();
    return newProject;
  }

  async getProjects(): Promise<
    Omit<Project, "videoBlob" | "audioBlob" | "micAudioBlob" | "webcamBlob">[]
  > {
    await this.ensureProjectStoreReady();
    return sortProjectsByDisplayOrder(await this.getProjectRecords());
  }

  /** One stored project record plus the stored key count, so a caller can patch its list in place. */
  async getProjectListEntry(id: string): Promise<{
    project: Omit<Project, "videoBlob" | "audioBlob" | "micAudioBlob" | "webcamBlob"> | null;
    count: number;
  }> {
    await this.ensureProjectStoreReady();
    const [project, count] = await Promise.all([this.loadProjectRecord(id), idbCount(PROJECTS_STORE)]);
    return { project, count };
  }

  async loadProject(id: string): Promise<Project | null> {
    await this.ensureProjectStoreReady();
    const project = await this.loadProjectRecord(id);
    if (!project) return null;

    const videoBlob = await this.loadVideoBlob(id);
    if (!videoBlob && !project.rawVideoPath && !isTimelineOnlyProject(project)) {
      return null;
    }

    const audioBlob = await this.loadAudioBlob(id);
    const micAudioBlob = await this.loadMicAudioBlob(id);
    const webcamBlob = await this.loadWebcamBlob(id);
    rememberStoredProjectMedia(id, { videoBlob, audioBlob, micAudioBlob, webcamBlob });
    return {
      ...project,
      videoBlob: videoBlob || undefined,
      audioBlob: audioBlob || undefined,
      micAudioBlob: micAudioBlob || undefined,
      webcamBlob: webcamBlob || undefined,
    };
  }

  async deleteProject(id: string): Promise<void> {
    await this.deleteProjects([id]);
  }

  async deleteProjects(ids: readonly string[]): Promise<void> {
    await this.ensureProjectStoreReady();
    const removed: StoredProjectRecord[] = [];
    try {
      for (const id of new Set(ids)) {
        const project = await this.deleteProjectQueued(id);
        if (project) removed.push(project);
      }
    } finally {
      // Also reclaim committed deletions if a later entry is busy.
      if (removed.length) await deleteProjectFiles(removed, await this.getProjectRecords());
    }
  }

  private async deleteProjectQueued(id: string, removal?: Removal): Promise<StoredProjectRecord | null> {
    if (!removal) {
      assertAudioImportWriteAllowed(id, true);
      this.invalidateEditorWrites(id);
    }
    const result = await this.writes.enqueue(id, async () => {
      if (removal && !removal.allowed()) return null;
      assertAudioImportWriteAllowed(id, true);
      const project = removal?.target ?? await this.loadProjectRecord(id);
      if (!project) return null;
      const guard = audioProjectWriteGuard(id, true, undefined, removal?.allowed, removal?.onInvalidated);
      try {
        const deleted = await idbDeleteProjectBundle(
          id, project, guard.isCurrent, guard.subscribe,
          removal ? tx => canPrune(tx, project, removal.policy) : undefined,
        );
        if (!deleted) return null;
      } catch (error) {
        if (removal && !guard.isCurrent()) return null;
        throw error;
      }
      if (removal) this.invalidateEditorWrites(id);
      forgetStoredProjectMedia(id);
      return project;
    });
    if (!result.applied) throw new Error(`Failed to delete project ${id}`);
    return result.value ?? null;
  }

  async updateProject(
    id: string,
    updates: Partial<Omit<Project, "id" | "createdAt" | "lastModified">>,
    intent?: ProjectWriteIntent,
    canCommit?: () => boolean,
    onInvalidated?: (listener: () => void) => () => void,
    audioFence?: AudioImportWriteFence,
  ): Promise<boolean> {
    await this.ensureProjectStoreReady();
    const timelineWrite = Object.keys(updates).length > 0;
    const { isCurrent, subscribe } = audioProjectWriteGuard(id, timelineWrite, audioFence, canCommit, onInvalidated);
    const result = await this.writes.enqueue(
      id,
      async () => {
        assertAudioImportWriteAllowed(id, timelineWrite, audioFence);
        if (!isCurrent()) return false;
        const previousProject = await this.loadProjectRecord(id);
        if (!isCurrent()) return false;
        if (PROJECT_SWITCH_DEBUG) {
          console.warn(
            `[ProjectSwitch] ${JSON.stringify({
              event: "project-manager:update",
              targetProjectId: id,
              prev: summarizeStoredProject(previousProject),
              updates: summarizeProjectUpdate(updates),
            })}`,
          );
        }
        const changedUpdates = omitUnchangedProjectMedia(id, updates);
        const updated = await idbUpdateProjectBundle(id, changedUpdates, isCurrent, subscribe);
        if (updated === undefined) return false;
        if (!updated) {
          throw new Error(`Cannot update missing project ${id}`);
        }
        rememberStoredProjectMedia(id, changedUpdates);
        markAudioImportCommitted(id, audioFence);
        return true;
      },
      intent,
    );
    return result.applied && result.value === true;
  }

  async renameProject(id: string, name: string): Promise<void> {
    await this.updateProject(id, { name: normalizeProjectName(name) });
  }

  async saveCompositionClipAssets(
    projectId: string,
    clipId: string,
    data: {
      videoBlob?: Blob;
      audioBlob?: Blob;
      micAudioBlob?: Blob;
      webcamBlob?: Blob;
      customBackground?: string;
    },
    intent?: ProjectWriteIntent,
  ): Promise<boolean> {
    await this.ensureProjectStoreReady();
    const key = buildCompositionAssetKey(projectId, clipId);
    const result = await this.writes.enqueue(
      projectId,
      () => {
        assertAudioImportWriteAllowed(projectId, true);
        return idbWriteCompositionAssetBundle(key, data, () => isAudioImportWriteAllowed(projectId),
          (listener) => subscribeAudioImportWriteInvalidation(projectId, undefined, listener));
      },
      intent,
    );
    return result.applied;
  }

  async updateProjectWithCompositionClipAssets(
    projectId: string,
    clipId: string,
    composition: ProjectComposition,
    data: {
      videoBlob?: Blob;
      audioBlob?: Blob;
      micAudioBlob?: Blob;
      webcamBlob?: Blob;
      customBackground?: string;
    },
    intent?: ProjectWriteIntent,
  ): Promise<boolean> {
    await this.ensureProjectStoreReady();
    const result = await this.writes.enqueue(
      projectId,
      async () => {
        assertAudioImportWriteAllowed(projectId, true);
        const updated = await idbUpdateProjectWithCompositionAssetBundle(
          projectId,
          clipId,
          composition,
          data,
          () => isAudioImportWriteAllowed(projectId),
          (listener) => subscribeAudioImportWriteInvalidation(projectId, undefined, listener),
        );
        if (!updated) {
          throw new Error(`Cannot update missing project ${projectId}`);
        }
      },
      intent,
    );
    return result.applied;
  }

  async loadCompositionClipAssets(
    projectId: string,
    clipId: string,
  ): Promise<{
    videoBlob: Blob | null;
    audioBlob: Blob | null;
    micAudioBlob: Blob | null;
    webcamBlob: Blob | null;
    customBackground: string | null;
  }> {
    const key = buildCompositionAssetKey(projectId, clipId);
    return {
      videoBlob: await this.loadBlobData("composition_videos", key),
      audioBlob: await this.loadBlobData("composition_audio", key),
      micAudioBlob: await this.loadBlobData("composition_mic_audio", key),
      webcamBlob: await this.loadBlobData("composition_webcam_videos", key),
      customBackground: await this.loadStringData(
        "composition_custom_backgrounds",
        key,
      ),
    };
  }

  async deleteCompositionClipAssets(
    projectId: string,
    clipId: string,
  ): Promise<void> {
    assertAudioImportWriteAllowed(projectId, true);
    const key = buildCompositionAssetKey(projectId, clipId);
    await idbDeleteCompositionAssetBundle(key, () => isAudioImportWriteAllowed(projectId),
      (listener) => subscribeAudioImportWriteInvalidation(projectId, undefined, listener));
  }

  private async ensureProjectStoreReady(): Promise<void> {
    if (!this.migrationPromise) {
      this.migrationPromise = this.migrateLegacyProjectStorage()
        .then(() => this.pruneProjects())
        .catch((error) => {
          this.migrationPromise = null;
          throw error;
        });
    }
    await this.migrationPromise;
  }

  private async migrateLegacyProjectStorage(): Promise<void> {
    const migrated = await this.getMetaValue<boolean>(PROJECT_MIGRATION_KEY);
    if (migrated) return;

    const existingRecords = await this.getProjectRecords();
    if (existingRecords.length > 0) {
      await this.setMetaValue(PROJECT_MIGRATION_KEY, true);
      localStorage.removeItem(LEGACY_PROJECTS_KEY);
      return;
    }

    const legacyProjects = this.getLegacyProjectsMeta();
    if (legacyProjects.length === 0) {
      await this.setMetaValue(PROJECT_MIGRATION_KEY, true);
      localStorage.removeItem(LEGACY_PROJECTS_KEY);
      return;
    }

    for (const legacyProject of legacyProjects) {
      if (!legacyProject?.id) continue;
      const record = await this.buildMigratedProjectRecord(legacyProject);
      await this.saveProjectRecord(record);
      await this.deleteLegacyInlineProjectData(legacyProject.id);
    }

    localStorage.removeItem(LEGACY_PROJECTS_KEY);
    await this.setMetaValue(PROJECT_MIGRATION_KEY, true);
  }

  private getLegacyProjectsMeta(): any[] {
    const projectsJson = localStorage.getItem(LEGACY_PROJECTS_KEY);
    if (!projectsJson) return [];
    try {
      const parsed = JSON.parse(projectsJson);
      return Array.isArray(parsed) ? parsed : [];
    } catch {
      return [];
    }
  }

  private async buildMigratedProjectRecord(
    legacyProject: any,
  ): Promise<StoredProjectRecord> {
    const migratedSegment =
      (await this.loadLegacySegmentData(legacyProject.id)) ?? legacyProject.segment;
    const migratedMousePositions =
      (await this.loadLegacyMouseData(legacyProject.id)) ??
      (Array.isArray(legacyProject.mousePositions)
        ? legacyProject.mousePositions
        : []);
    const migratedThumbnail =
      (await this.loadLegacyThumbnailData(legacyProject.id)) ??
      legacyProject.thumbnail ??
      undefined;
    const migratedCustomBackground =
      (await this.loadLegacyCustomBackgroundData(legacyProject.id)) ??
      legacyProject.backgroundConfig?.customBackground ??
      undefined;

    return {
      ...legacyProject,
      mousePositions: migratedMousePositions,
      segment: migratedSegment,
      thumbnail: migratedThumbnail,
      backgroundConfig: legacyProject.backgroundConfig
        ? {
            ...legacyProject.backgroundConfig,
            customBackground: migratedCustomBackground,
          }
        : legacyProject.backgroundConfig,
    } as StoredProjectRecord;
  }

  private pruneProjects(): Promise<void> {
    // A cleanup failure must never turn a successful recording into a failed save.
    this.pruning = this.pruning.then(() => this.pruneProjectsNow())
      .catch(error => { notifyUserError("projectDeleteFailed", error); });
    return this.pruning;
  }

  private async pruneProjectsNow(): Promise<void> {
    const saved = this.retention.current;
    if (await idbCount(PROJECTS_STORE) <= saved.limit) return;
    const projects = sortProjectsByDisplayOrder(await this.getProjectRecords());
    // Protected older projects may exceed the target. Never substitute a
    // newer project for a protected one, even when saving a new recording.
    const removed: StoredProjectRecord[] = [];
    try {
      for (const project of projects.slice(saved.limit).reverse()) {
        if (saved !== this.retention.current) break;
        const removal = this.retention.removal(saved, project);
        if (removal && await this.deleteProjectQueued(project.id, removal)) {
          removed.push(project);
        }
      }
    } finally {
      if (removed.length && saved.includeRecordings) {
        // Re-read live references once per batch, including intervening saves.
        await deleteProjectFiles(removed, await this.getProjectRecords());
      }
    }
  }

  private async deleteLegacyInlineProjectData(id: string): Promise<void> {
    await Promise.all([
      idbDelete("mouse", id),
      idbDelete("segments", id),
      idbDelete("thumbnails", id),
      idbDelete("custom_backgrounds", id),
    ]);
  }

  private async getProjectRecords(): Promise<StoredProjectRecord[]> {
    return (await idbGetAll<StoredProjectRecord>(PROJECTS_STORE)).filter(
      Boolean,
    );
  }

  private async loadProjectRecord(
    id: string,
  ): Promise<StoredProjectRecord | null> {
    return (await idbGet<StoredProjectRecord>(PROJECTS_STORE, id)) ?? null;
  }

  private async saveProjectRecord(project: StoredProjectRecord): Promise<void> {
    await idbPut(PROJECTS_STORE, project);
  }

  private async getMetaValue<T>(key: string): Promise<T | null> {
    return (await idbGet<T>(APP_META_STORE, key)) ?? null;
  }

  private async setMetaValue<T>(key: string, value: T): Promise<void> {
    await idbPut(APP_META_STORE, value, key);
  }

  private async loadLegacySegmentData(id: string): Promise<any | null> {
    return idbGet("segments", id);
  }

  private async loadLegacyMouseData(id: string): Promise<any[] | null> {
    return idbGet("mouse", id);
  }

  private async loadLegacyThumbnailData(id: string): Promise<string | null> {
    return idbGet("thumbnails", id);
  }

  private async loadLegacyCustomBackgroundData(
    id: string,
  ): Promise<string | null> {
    return idbGet("custom_backgrounds", id);
  }

  private async loadBlobData(storeName: string, key: string): Promise<Blob | null> {
    return idbGet(storeName, key);
  }

  private async loadStringData(
    storeName: string,
    key: string,
  ): Promise<string | null> {
    return idbGet(storeName, key);
  }

  private async loadVideoBlob(id: string): Promise<Blob | null> {
    return idbGet("videos", id);
  }

  private async loadAudioBlob(id: string): Promise<Blob | null> {
    return idbGet("audio", id);
  }

  private async loadMicAudioBlob(id: string): Promise<Blob | null> {
    return idbGet("mic_audio", id);
  }

  private async loadWebcamBlob(id: string): Promise<Blob | null> {
    return idbGet("webcam_videos", id);
  }

}

export const projectManager = new ProjectManager();

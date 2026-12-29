import { useState, useCallback, useEffect, useRef } from "react";
import { invoke } from "@/lib/ipc";
import { BackgroundConfig, type ProjectComposition } from "@/types/video";
import { DEFAULT_BUILT_IN_BACKGROUND_ID } from "@/lib/backgroundPresets";
import { projectManager } from "@/lib/projectManager";
import { collectProjectCustomBackgroundUrls } from "@/lib/projectMetadata";
import { useSynchronizedState } from "@/hooks/useSynchronizedState";
import { notifyUserError } from "@/lib/userNotifications";

export const RECENT_UPLOADS_KEY = "screen-record-recent-uploads-v1";

export function normalizeRecentUploadLimit(value: unknown): number {
  const parsed = Number(value);
  return Number.isFinite(parsed) ? Math.min(24, Math.max(4, Math.round(parsed))) : 12;
}

function initialUploadLimit() {
  return normalizeRecentUploadLimit((window as any).__SR_INITIAL_UPLOAD_LIMIT__);
}

function readRecentUploads() {
  try {
    const raw = localStorage.getItem(RECENT_UPLOADS_KEY);
    const parsed: unknown = raw === null ? [] : JSON.parse(raw);
    if (!Array.isArray(parsed) || !parsed.every((v): v is string => typeof v === "string" && !!v.trim())) {
      return null;
    }
    return { raw, items: parsed.slice(0, initialUploadLimit()) };
  } catch {
    return null;
  }
}

export interface BackgroundUploadTarget {
  projectId: string | null;
  clipId: string | null;
  backgroundType: string;
  customBackground?: string;
  selectionRevision: number;
  clipRevision: number;
}

interface UseBackgroundUploadParams {
  backgroundConfig: BackgroundConfig;
  composition: ProjectComposition | null;
  setBackgroundConfig: (
    updater: BackgroundConfig | ((prev: BackgroundConfig) => BackgroundConfig),
  ) => void;
  getUploadTarget: () => BackgroundUploadTarget | null;
  applyUploadedBackground: (url: string) => void;
}

export function useBackgroundUpload({
  backgroundConfig,
  composition,
  setBackgroundConfig,
  getUploadTarget,
  applyUploadedBackground,
}: UseBackgroundUploadParams) {
  const [initial] = useState(readRecentUploads);
  const expectedList = useRef(initial?.raw);
  const recentUploadLimitRef = useRef(initialUploadLimit());
  const [recentUploads, setRecentUploads, recentUploadsRef] = useSynchronizedState<string[]>(
    () => initial?.items ?? [],
  );
  const [isBackgroundUploadProcessing, setIsBackgroundUploadProcessing] =
    useState(false);
  const pendingUploadsRef = useRef(0);
  const lastUploadRef = useRef(0);
  const backgroundIoRef = useRef<Promise<void>>(Promise.resolve());
  const enqueueBackgroundIo = useCallback(<T,>(operation: () => Promise<T>) => {
    const result = backgroundIoRef.current.then(operation);
    backgroundIoRef.current = result.then(() => undefined, () => undefined);
    return result;
  }, []);
  const activeProjectBackgrounds = collectProjectCustomBackgroundUrls([
    { backgroundConfig, composition: composition ?? undefined },
  ]);
  const activeProjectBackgroundKey = [...activeProjectBackgrounds]
    .sort()
    .join("\u0000");
  const activeProjectBackgroundsRef = useRef(activeProjectBackgrounds);
  activeProjectBackgroundsRef.current = activeProjectBackgrounds;

  useEffect(() => {
    let cancelled = false;
    const saved = JSON.stringify(recentUploads);
    try {
      if (expectedList.current === undefined || localStorage.getItem(RECENT_UPLOADS_KEY) !== expectedList.current) {
        throw new Error("Background list unreadable or changed in another editor");
      }
      if (expectedList.current !== saved) localStorage.setItem(RECENT_UPLOADS_KEY, saved);
      expectedList.current = saved;
    } catch (error) {
      notifyUserError("backgroundListUnavailable", error);
      return;
    }
    const reconcile = async () => {
      const projectUrls = await projectManager.getManagedCustomBackgroundUrls();
      if (cancelled) return;
      await enqueueBackgroundIo(async () => {
        if (cancelled || recentUploadsRef.current !== recentUploads || localStorage.getItem(RECENT_UPLOADS_KEY) !== saved) return;
        const retainedUrls = [...new Set([
          ...recentUploadsRef.current,
          ...projectUrls,
          ...activeProjectBackgroundsRef.current,
        ].filter(Boolean))];
        await invoke("reconcile_uploaded_backgrounds", { retainedUrls });
      });
    };
    void reconcile().catch((error) => console.warn("Failed to reconcile uploaded backgrounds:", error));
    return () => { cancelled = true; };
  }, [activeProjectBackgroundKey, enqueueBackgroundIo, recentUploads, recentUploadsRef]);

  useEffect(() => {
    const applyHostLimit = (event: Event) => {
      const limit = normalizeRecentUploadLimit((event as CustomEvent<number>).detail);
      if (limit === recentUploadLimitRef.current) return;
      recentUploadLimitRef.current = limit;
      setRecentUploads((previous) => previous.length > limit ? previous.slice(0, limit) : previous);
    };
    window.addEventListener("sr-upload-limit", applyHostLimit);
    return () => window.removeEventListener("sr-upload-limit", applyHostLimit);
  }, []);

  const handleBackgroundUpload = useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      const inputEl = e.currentTarget;
      const file = e.target.files?.[0];
      if (file) {
        const target = getUploadTarget();
        if (!target) {
          notifyUserError("backgroundUploadWait");
          inputEl.value = "";
          return;
        }
        const uploadId = ++lastUploadRef.current;
        pendingUploadsRef.current += 1;
        setIsBackgroundUploadProcessing(true);
        const img = new Image();

        img.onload = async () => {
          try {
            // Cap backgrounds at 2.5K to ensure instant decode and zero lag.
            // The GPU shader scales it up using object-fit: cover.
            const MAX_DIM = 2560;
            let w = img.naturalWidth;
            let h = img.naturalHeight;
            if (w > MAX_DIM || h > MAX_DIM) {
              const ratio = Math.min(MAX_DIM / w, MAX_DIM / h);
              w = Math.round(w * ratio);
              h = Math.round(h * ratio);
            }

            const canvas = document.createElement("canvas");
            canvas.width = w;
            canvas.height = h;
            const ctx = canvas.getContext("2d");
            if (!ctx) throw new Error("Failed to get 2D canvas context");
            ctx.imageSmoothingEnabled = true;
            ctx.imageSmoothingQuality = "high";
            ctx.drawImage(img, 0, 0, w, h);

            // Convert to JPEG to reduce IPC payload size (backgrounds do not need alpha).
            const dataUrl = canvas.toDataURL("image/jpeg", 0.92);
            const imageUrl = await enqueueBackgroundIo(async () => {
              const url = await invoke<string>("save_uploaded_bg_data_url", { dataUrl });
              setRecentUploads((prev) =>
                [url, ...prev.filter((v) => v !== url)].slice(0, recentUploadLimitRef.current),
              );
              return url;
            });
            const current = getUploadTarget();
            if (uploadId === lastUploadRef.current && current &&
                current.projectId === target.projectId && current.clipId === target.clipId &&
                current.selectionRevision === target.selectionRevision &&
                current.clipRevision === target.clipRevision &&
                current.backgroundType === target.backgroundType &&
                current.customBackground === target.customBackground) {
              applyUploadedBackground(imageUrl);
            } else {
              notifyUserError("backgroundUploadTargetChanged");
            }
            void invoke("prewarm_custom_background", { url: imageUrl })
              .catch((error) => console.warn("Failed to prewarm uploaded background:", error));
          } catch (err) {
            console.error(
              "[Background] Failed to persist uploaded image:",
              err,
            );
            notifyUserError("backgroundUploadFailed");
          } finally {
            URL.revokeObjectURL(img.src);
            pendingUploadsRef.current -= 1;
            setIsBackgroundUploadProcessing(pendingUploadsRef.current > 0);
            inputEl.value = "";
          }
        };

        img.onerror = () => {
          URL.revokeObjectURL(img.src);
          pendingUploadsRef.current -= 1;
          setIsBackgroundUploadProcessing(pendingUploadsRef.current > 0);
          inputEl.value = "";
          notifyUserError("backgroundUploadFailed");
        };

        img.src = URL.createObjectURL(file);
      }
    },
    [applyUploadedBackground, enqueueBackgroundIo, getUploadTarget, setRecentUploads],
  );

  const handleRemoveRecentUpload = useCallback((imageUrl: string) => {
    setRecentUploads((prev) => prev.filter((v) => v !== imageUrl));
    setBackgroundConfig((prev) => {
      if (
        prev.backgroundType === "custom" &&
        prev.customBackground === imageUrl
      ) {
        return {
          ...prev,
          backgroundType: DEFAULT_BUILT_IN_BACKGROUND_ID,
          customBackground: undefined,
        };
      }
      return prev;
    });
  }, []);

  return {
    recentUploads,
    isBackgroundUploadProcessing,
    handleBackgroundUpload,
    handleRemoveRecentUpload,
  };
}

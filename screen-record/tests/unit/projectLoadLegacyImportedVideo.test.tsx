import { act, renderHook } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { useProjects } from '@/hooks/useProjects';
import { loadProjectVideo } from '@/hooks/useProjects/loadProjectMedia';
import { invoke } from '@/lib/ipc';
import { projectManager } from '@/lib/projectManager';
import { DEFAULT_BACKGROUND_CONFIG } from '@/lib/appUtils';
import type { Project, VideoSegment } from '@/types/video';

vi.mock('@/lib/ipc', () => ({ invoke: vi.fn(), logToHost: vi.fn() }));
vi.mock('@/lib/projectManager', () => ({ projectManager: {
  holdProject: () => () => undefined,
  loadProject: vi.fn(), getProjects: vi.fn(async () => []), setActiveProjectId: vi.fn(),
  invalidateEditorWrites: vi.fn(), updateProject: vi.fn(async () => undefined),
} }));
vi.mock('@/hooks/useProjects/loadProjectMedia', () => ({
  loadProjectVideo: vi.fn(async () => ''),
  loadProjectAudioMedia: vi.fn(async () => ({})),
}));

// Contract: the media server streams only recorder-owned files, so an older
// imported project that still points at the user's original video is copied
// into managed storage natively and never fetched from its original path.

const original = 'D:\\Videos\\holiday.mp4';
const managed = 'C:\\Users\\me\\AppData\\Local\\screen-goated-toolbox\\recordings\\imported-1.mp4';

it('copies a legacy imported video into managed storage instead of streaming the original', async () => {
  vi.mocked(invoke).mockImplementation(async (command: string) =>
    command === 'import_video_path' ? { path: managed, hasAudio: false } : undefined);
  const fetchSpy = vi.spyOn(globalThis, 'fetch');
  const segment = { trimStart: 0, trimEnd: 4, trimSegments: [{ id: 'kept', startTime: 0, endTime: 4 }],
    textSegments: [] } as unknown as VideoSegment;
  vi.mocked(projectManager.loadProject).mockResolvedValue({
    id: 'legacy', name: 'Legacy', createdAt: 0, lastModified: 0, duration: 4, segment,
    backgroundConfig: DEFAULT_BACKGROUND_CONFIG, mousePositions: [], recordingMode: 'imported',
    rawVideoPath: original,
  } as unknown as Project);
  const noop = vi.fn();
  const hook = renderHook(() => useProjects({
    videoControllerRef: { current: undefined }, setCurrentVideo: noop, setCurrentAudio: noop,
    setCurrentMicAudio: noop, setCurrentWebcamVideo: noop, setSegment: noop,
    setBackgroundConfig: noop, setMousePositions: noop, setThumbnails: noop, onProjectLoaded: noop,
    currentVideo: null, currentAudio: null, currentMicAudio: null,
  }));
  await act(async () => { await hook.result.current.handleLoadProject('legacy'); });

  expect(invoke).toHaveBeenCalledWith('import_video_path', expect.objectContaining({ path: original }));
  expect(fetchSpy).not.toHaveBeenCalled();
  expect(projectManager.updateProject).toHaveBeenCalledWith('legacy', expect.objectContaining({
    rawVideoPath: managed,
    segment: expect.objectContaining({ deviceAudioAvailable: false }),
  }));
  expect(vi.mocked(loadProjectVideo).mock.calls.at(-1)?.[0]).toMatchObject({ rawVideoPath: managed });
  fetchSpy.mockRestore();
  hook.unmount();
});

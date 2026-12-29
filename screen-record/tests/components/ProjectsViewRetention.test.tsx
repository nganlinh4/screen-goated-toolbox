import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ProjectsView } from "@/components/ProjectsView";
import { useSettingsProvider } from "@/hooks/useSettings";
import { projectManager } from "@/lib/projectManager";
import { idbCreateProjectBundle } from "@/lib/projectStorage";
import { invoke } from "@/lib/ipc";
import type { Project } from "@/types/video";

vi.mock("@/lib/ipc", () => ({ invoke: vi.fn(async () => undefined) }));

describe("central recorder settings", () => {
  it("applies a saved policy even when the Projects view is closed, with no local editor or review", async () => {
    const settings = renderHook(useSettingsProvider);
    for (let index = 0; index < 12; index++) {
      await idbCreateProjectBundle({
        id: `p${index}`, name: `Project ${index}`, createdAt: index, lastModified: index,
        duration: 1, segment: { trimStart: 0, trimEnd: 1, trimSegments: [] },
        backgroundConfig: { scale: 100, borderRadius: 0, backgroundType: "solid" }, mousePositions: [],
        rawVideoPath: index === 1 ? "take.mp4" : undefined,
      } as Project);
    }
    const push = (data: object) => act(() => {
      window.dispatchEvent(new MessageEvent("message", { data: {
        type: "sr-set-settings", projectLimit: 10, ...data,
      } }));
    });
    const changed = vi.fn();
    window.addEventListener("sr-project-retention-changed", changed);
    try {
      push({ includeRecordedProjects: "true" });
      await waitFor(() => expect(changed).toHaveBeenCalledTimes(1));
      const retained = await projectManager.getProjects();
      expect(retained).toHaveLength(11);
      expect(retained.at(-1)?.id).toBe("p1");
      expect(invoke).not.toHaveBeenCalled();
      const view = render(<ProjectsView projects={retained} onLoadProject={vi.fn()}
        onClearProjects={vi.fn()} onDeleteProject={vi.fn()} onRenameProject={vi.fn()} onClose={vi.fn()} />);
      expect(screen.queryByRole("slider")).toBeNull();
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(view.container.querySelector(".projects-count")).toHaveTextContent("11");
      view.unmount();

      push({ includeRecordedProjects: true });
      await waitFor(() => expect(changed).toHaveBeenCalledTimes(2));
      expect(await projectManager.getProjects()).toHaveLength(10);
      expect(vi.mocked(invoke).mock.calls).toEqual([["delete_file", { path: "take.mp4" }]]);
      push({ includeRecordedProjects: true, lang: "ko" });
      expect(settings.result.current.lang).toBe("ko");
      expect(changed).toHaveBeenCalledTimes(2);
    } finally {
      window.removeEventListener("sr-project-retention-changed", changed);
    }
  });
});

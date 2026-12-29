import { describe, expect, it, vi } from "vitest";
import {
  clearProjectsAfterClosingActive,
  deleteProjectAfterClosingActive,
} from "@/lib/projectLifecycleActions";

describe("project lifecycle actions", () => {
  it("does not delete an active project when the editor cannot close", async () => {
    const closeProject = vi.fn(async () => false);
    const deleteProjects = vi.fn(async () => undefined);
    const reloadProjects = vi.fn(async () => undefined);

    await expect(deleteProjectAfterClosingActive("active", "active", {
      closeProject,
      deleteProjects,
      reloadProjects,
    })).resolves.toBe(false);
    expect(deleteProjects).not.toHaveBeenCalled();
    expect(reloadProjects).not.toHaveBeenCalled();
  });

  it("closes the editor before deleting the active project", async () => {
    const order: string[] = [];
    await deleteProjectAfterClosingActive("active", "active", {
      closeProject: async () => { order.push("close"); return true; },
      deleteProjects: async () => { order.push("delete"); },
      reloadProjects: async () => { order.push("reload"); },
    });
    expect(order).toEqual(["close", "delete", "reload"]);
  });

  it("refreshes the visible list even if a batch stops after deleting some entries", async () => {
    const reloadProjects = vi.fn(async () => undefined);
    const deleteProjects = vi.fn(async () => { throw new Error("busy"); });
    await expect(clearProjectsAfterClosingActive(["first", "second"], null, {
      closeProject: async () => true, reloadProjects, deleteProjects,
    })).rejects.toThrow("busy");
    expect(deleteProjects).toHaveBeenCalledWith(["first", "second"]);
    expect(reloadProjects).toHaveBeenCalledOnce();
  });

  it("does not clear projects when closing the active editor fails", async () => {
    const deleteProjects = vi.fn(async () => undefined);
    const result = await clearProjectsAfterClosingActive(
      ["active", "other"],
      "active",
      {
        closeProject: async () => false,
        deleteProjects,
        reloadProjects: async () => undefined,
      },
    );
    expect(result).toBe(false);
    expect(deleteProjects).not.toHaveBeenCalled();
  });
});

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ProjectsView } from "@/components/ProjectsView";
import type { Project } from "@/types/video";
import en from "@/i18n/en";
const project = {
  id: "project-1",
  name: "Accessible project",
  createdAt: 1,
  lastModified: 1,
  duration: 5,
  segment: { trimStart: 0, trimEnd: 5, trimSegments: [] },
  backgroundConfig: {
    scale: 1,
    borderRadius: 0,
    backgroundType: "solid",
  },
  mousePositions: [],
} as Project;

describe("ProjectsView accessibility", () => {
  it("exposes project cards and compact controls with native semantics", () => {
    const onLoadProject = vi.fn();
    render(
      <ProjectsView
        projects={[project]}
        onLoadProject={onLoadProject}
        onClearProjects={async () => undefined}
        onDeleteProject={async () => undefined}
        onRenameProject={async () => undefined}
        onClose={() => undefined}
      />,
    );

    const projectButton = screen.getByRole("button", {
      name: "Accessible project",
    });
    expect(screen.queryByRole("slider")).toBeNull();
    expect(screen.getByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(
      screen.getByRole("button", {
        name: en.deleteProjectNamedLabel.replace("{name}", "Accessible project"),
      }),
    ).toBeInTheDocument();

    fireEvent.click(projectButton);
    expect(onLoadProject).toHaveBeenCalledWith("project-1");
  });

  function renderView(overrides: Partial<Parameters<typeof ProjectsView>[0]> = {}) {
    const props = {
      projects: [project], onLoadProject: vi.fn(),
      onClearProjects: vi.fn(async () => undefined), onDeleteProject: vi.fn(async () => undefined),
      onRenameProject: vi.fn(async () => undefined), onClose: vi.fn(), ...overrides,
    };
    render(<ProjectsView {...props} />);
    return props;
  }

  it("deletes only the named project in one action", async () => {
    const props = renderView();
    fireEvent.click(screen.getByRole("button", { name: en.deleteProjectNamedLabel.replace("{name}", "Accessible project") }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(props.onClearProjects).not.toHaveBeenCalled();
    await vi.waitFor(() => expect(props.onDeleteProject).toHaveBeenCalledExactlyOnceWith("project-1"));
  });

  it("renames from the keyboard and writes once when Enter is followed by blur", async () => {
    const props = renderView();
    fireEvent.click(screen.getByRole("button", { name: "Rename: Accessible project" }));
    const input = screen.getByDisplayValue("Accessible project");
    fireEvent.change(input, { target: { value: "Renamed" } });
    fireEvent.keyDown(input, { key: "Enter" });
    fireEvent.blur(input);
    await vi.waitFor(() => expect(props.onRenameProject).toHaveBeenCalledExactlyOnceWith("project-1", "Renamed"));
  });

  it("cancels a rename with Escape without closing Projects or writing", () => {
    const props = renderView();
    fireEvent.click(screen.getByRole("button", { name: "Rename: Accessible project" }));
    const input = screen.getByDisplayValue("Accessible project");
    fireEvent.change(input, { target: { value: "Draft" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByDisplayValue("Draft")).not.toBeInTheDocument();
    expect(props.onRenameProject).not.toHaveBeenCalled();
    expect(props.onClose).not.toHaveBeenCalled();
  });

  it("leaves an Escape that a dialog already handled to that dialog", () => {
    const props = renderView();
    const handled = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    handled.preventDefault();
    act(() => { window.dispatchEvent(handled); });
    expect(props.onClose).not.toHaveBeenCalled();
    act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); });
    expect(props.onClose).toHaveBeenCalled();
  });

  it("closes the overlay after loading a project that has no thumbnail, and only once", async () => {
    let finishLoad: () => void = () => undefined;
    const onLoadProject = vi.fn(() => new Promise<void>((resolve) => { finishLoad = resolve; }));
    const props = renderView({ onLoadProject });
    const projectButton = screen.getByRole("button", { name: "Accessible project" });

    fireEvent.click(projectButton);
    fireEvent.click(projectButton);
    expect(onLoadProject).toHaveBeenCalledTimes(1);
    expect(props.onClose).not.toHaveBeenCalled();

    finishLoad();
    await waitFor(() => expect(props.onClose).toHaveBeenCalledTimes(1));
  });

  it("states what the bulk action deletes and ignores repeated clicks while busy", async () => {
    let finish!: () => void;
    const props = renderView({ onClearProjects: vi.fn(() => new Promise<void>(resolve => { finish = resolve; })) });
    const clear = screen.getByRole("button", { name: en.deleteAllProjects });
    fireEvent.click(clear);
    fireEvent.click(clear);
    expect(props.onClearProjects).toHaveBeenCalledTimes(1);
    expect(clear).toBeDisabled();
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { finish(); });
    expect(clear).toBeEnabled();
  });
});

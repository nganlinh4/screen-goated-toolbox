import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { RecentControls } from "../src/RecentControls";

function push(count: number) {
  act(() => window.__TTS_SET_STATE__!({
    player: { recent: Array.from({ length: count }, (_, i) => ({ id: String(i) })) },
  } as never));
}

describe("recent clip retention", () => {
  afterEach(() => {
    cleanup();
    delete window.invoke;
    act(() => window.__TTS_SET_STATE__!({} as never));
  });

  it("leaves limits to Settings and clears the list in one action", async () => {
    const invoke = vi.fn().mockResolvedValue(null);
    window.invoke = invoke;
    push(9);
    const view = render(<RecentControls />);
    expect(view.queryByRole("slider")).toBeNull();
    push(10);
    expect(invoke).not.toHaveBeenCalled();
    await act(async () => { fireEvent.click(view.getByRole("button")); });
    expect(invoke.mock.calls).toEqual([["clear_recent", {}]]);
    expect(view.queryByRole("dialog")).toBeNull();
    push(0);
    expect((view.getByRole("button") as HTMLButtonElement).disabled).toBe(true);
  });

  it("ignores repeat clicks until the host replies", async () => {
    let finish!: () => void;
    const invoke = vi.fn().mockReturnValue(new Promise<void>(resolve => { finish = resolve; }));
    window.invoke = invoke;
    push(7);
    const view = render(<RecentControls />);
    fireEvent.click(view.getByRole("button"));
    fireEvent.click(view.getByRole("button"));
    expect(invoke).toHaveBeenCalledTimes(1);
    await act(async () => { finish(); });
  });

  it("keeps the list and allows a retry if clearing fails", async () => {
    const invoke = vi.fn().mockRejectedValueOnce(new Error("unavailable")).mockResolvedValue(null);
    window.invoke = invoke;
    push(8);
    const view = render(<RecentControls />);
    await act(async () => { fireEvent.click(view.getByRole("button")); });
    expect(view.getByRole("alert")).toBeTruthy();
    expect(view.getByText(/· 8/)).toBeTruthy();
    await act(async () => { fireEvent.click(view.getByRole("button")); });
    expect(view.queryByRole("alert")).toBeNull();
    expect(invoke.mock.calls).toEqual(Array(2).fill(["clear_recent", {}]));
  });
});

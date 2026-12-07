import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { UserNotificationRegion } from "@/components/UserNotificationRegion";
import { LocalizedError } from "@/lib/failureText";
import { notifyUserError } from "@/lib/userNotifications";

function windowError(message: string, error?: unknown) {
  act(() => {
    window.dispatchEvent(new ErrorEvent("error", { message, error }));
  });
}

function unhandledRejection(reason: unknown) {
  act(() => {
    window.dispatchEvent(Object.assign(new Event("unhandledrejection"), { reason }));
  });
}

describe("UserNotificationRegion", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(console, "error").mockImplementation(() => undefined);
  });
  afterEach(() => vi.useRealTimers());

  it("shows the classified cause as a second line, never the raw text", () => {
    render(<UserNotificationRegion />);
    act(() => notifyUserError("copyMediaFailed", new Error("INVALID_API_KEY:gemini")));
    expect(screen.getByRole("alert")).toHaveTextContent("Could not copy this media file.");
    expect(document.querySelector(".user-notification-cause")).toHaveTextContent("Gemini rejected the API key");
    expect(screen.getByRole("alert")).not.toHaveTextContent("INVALID_API_KEY");
  });

  it("shows an app sentence carried by a localized error as the cause", () => {
    render(<UserNotificationRegion />);
    act(() => notifyUserError("projectSaveFailed", new LocalizedError("audioImportInProgress")));
    expect(document.querySelector(".user-notification-cause"))
      .toHaveTextContent("Audio import is in progress");
  });

  it("ignores ResizeObserver loop warnings, opaque script errors, and aborted promises", () => {
    render(<UserNotificationRegion />);
    windowError("ResizeObserver loop completed with undelivered notifications.");
    windowError("ResizeObserver loop limit exceeded");
    windowError("Script error.");
    unhandledRejection(new DOMException("The play() request was interrupted", "AbortError"));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("never lets the catch-all replace a specific notice on screen", () => {
    render(<UserNotificationRegion />);
    act(() => notifyUserError("rawVideoSaveFailed", new Error("There is not enough space on the disk.")));
    windowError("Uncaught TypeError: x is undefined", new TypeError("x is undefined"));
    expect(screen.getByRole("alert")).toHaveTextContent("Could not save the raw video.");
    expect(screen.getByRole("alert")).toHaveTextContent("The drive is full.");
  });

  it("rate-limits the catch-all and lets a specific notice replace it", () => {
    render(<UserNotificationRegion />);
    unhandledRejection(new Error("NO_API_KEY:groq"));
    expect(screen.getByRole("alert")).toHaveTextContent("The recorder encountered an unexpected error.");
    expect(screen.getByRole("alert")).toHaveTextContent("No API key for Groq.");

    act(() => vi.advanceTimersByTime(6500));
    expect(screen.queryByRole("alert")).toBeNull();
    windowError("Uncaught Error: again", new Error("again"));
    expect(screen.queryByRole("alert")).toBeNull();

    act(() => vi.advanceTimersByTime(10000));
    windowError("Uncaught Error: later", new Error("later"));
    expect(screen.getByRole("alert")).toHaveTextContent("The recorder encountered an unexpected error.");
    act(() => notifyUserError("frameSaveFailed"));
    expect(screen.getByRole("alert")).toHaveTextContent("Could not save frame");
  });

  it("keeps a repeated notice on screen instead of stacking or re-announcing it", () => {
    render(<UserNotificationRegion />);
    const alertBefore = (() => {
      act(() => notifyUserError("copyMediaFailed", "timed out"));
      return screen.getByRole("alert");
    })();
    act(() => vi.advanceTimersByTime(5000));
    act(() => notifyUserError("copyMediaFailed", "timed out"));
    act(() => vi.advanceTimersByTime(5000));
    expect(screen.getByRole("alert")).toBe(alertBefore);
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });
});

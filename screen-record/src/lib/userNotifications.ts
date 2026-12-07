import type { Translations } from "@/i18n";
import { logToHost } from "@/lib/ipc";
import { classifyFailure, failureDetailText, type FailureCause } from "@/lib/failureCause";
import { failureSentence, LocalizedError } from "@/lib/failureText";

export const USER_NOTIFICATION_EVENT = "sgt-recorder-user-notification";

export interface UserNotificationDetail {
  id: number;
  messageKey: keyof Translations;
  /** Why it failed, worded by the region as a second line. */
  cause?: FailureCause;
  /** A specific app sentence that explains the failure, shown as the second line. */
  causeKey?: keyof Translations;
  /** Raised by the window catch-all rather than by the failing action. */
  generic?: boolean;
}

let nextNotificationId = 1;

/** Raw failure text belongs in the logs, never on screen. */
export function logFailureDetail(context: string, error: unknown): void {
  console.error(`[Recorder] ${context}`, error);
  const detail = failureDetailText(error);
  if (!detail) return;
  try {
    logToHost(`[Recorder][Failure] ${context}: ${detail.replace(/\s+/g, " ").slice(0, 500)}`);
  } catch {
    // Logging must never turn a reported failure into a second one.
  }
}

/** Log the raw failure and return the localized sentence to show instead. */
export function userFailureMessage(
  t: Translations,
  context: string,
  error: unknown,
  headline: string,
): string {
  logFailureDetail(context, error);
  return failureSentence(t, error, headline);
}

export function notifyUserError(
  messageKey: keyof Translations,
  error?: unknown,
  options: { generic?: boolean } = {},
): void {
  if (error !== undefined) logFailureDetail(messageKey, error);
  const outcomeUnknown = (error instanceof Error ? error.message : error) === "SGT_SETTINGS_OUTCOME_UNKNOWN";
  const detail: UserNotificationDetail = {
    id: nextNotificationId++,
    messageKey: outcomeUnknown ? "settingsOutcomeUnknown" : messageKey,
  };
  if (!outcomeUnknown && error instanceof LocalizedError) detail.causeKey = error.messageKey;
  const cause = outcomeUnknown || detail.causeKey ? null : classifyFailure(error);
  if (cause) detail.cause = cause;
  if (options.generic) detail.generic = true;
  window.dispatchEvent(new CustomEvent<UserNotificationDetail>(USER_NOTIFICATION_EVENT, { detail }));
}

const BENIGN_WINDOW_ERRORS = [
  /ResizeObserver loop (completed with undelivered notifications|limit exceeded)/i,
];

/**
 * Window errors that report nothing the user can act on: ResizeObserver loop
 * warnings, opaque cross-origin "Script error." events, and aborted media or
 * fetch promises.
 */
export function isBenignWindowError(message: string, error: unknown): boolean {
  if (BENIGN_WINDOW_ERRORS.some((pattern) => pattern.test(message))) return true;
  if (/^Script error\.?$/i.test(message.trim()) && !error) return true;
  return typeof DOMException !== "undefined" && error instanceof DOMException && error.name === "AbortError";
}

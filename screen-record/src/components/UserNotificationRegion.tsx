import { useCallback, useEffect, useRef, useState } from "react";
import { X } from "@/components/ui/MaterialIcon";
import { useSettings } from "@/hooks/useSettings";
import { failureDetailText } from "@/lib/failureCause";
import { describeFailureCause } from "@/lib/failureText";
import {
  isBenignWindowError,
  notifyUserError,
  USER_NOTIFICATION_EVENT,
  type UserNotificationDetail,
} from "@/lib/userNotifications";

const DISPLAY_MS = 6000;
/** At most one catch-all notice in this window; the rest go to the log only. */
const GENERIC_COOLDOWN_MS = 10000;

const sameNotice = (a: UserNotificationDetail, b: UserNotificationDetail) =>
  a.messageKey === b.messageKey && a.causeKey === b.causeKey
  && a.cause?.code === b.cause?.code && a.cause?.provider === b.cause?.provider;

export function UserNotificationRegion() {
  const { t } = useSettings();
  const [notification, setNotification] = useState<UserNotificationDetail | null>(null);
  const currentRef = useRef<UserNotificationDetail | null>(null);
  const timerRef = useRef<number | null>(null);
  const lastGenericAtRef = useRef(Number.NEGATIVE_INFINITY);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = null;
  }, []);
  const dismiss = useCallback(() => {
    clearTimer();
    currentRef.current = null;
    setNotification(null);
  }, [clearTimer]);

  useEffect(() => {
    const show = (detail: UserNotificationDetail) => {
      const current = currentRef.current;
      // A catch-all never replaces the specific notice that explains the failure.
      if (detail.generic && current && !current.generic) return;
      clearTimer();
      timerRef.current = window.setTimeout(dismiss, DISPLAY_MS);
      // A repeat of the notice on screen only keeps it visible longer.
      if (current && sameNotice(current, detail)) return;
      currentRef.current = detail;
      setNotification(detail);
    };
    const onNotification = (event: Event) => {
      show((event as CustomEvent<UserNotificationDetail>).detail);
    };
    const reportUnexpected = (message: string, error: unknown) => {
      if (isBenignWindowError(message, error)) return;
      const now = Date.now();
      if (now - lastGenericAtRef.current < GENERIC_COOLDOWN_MS) {
        console.error("[Recorder] unexpectedError (rate-limited)", error ?? message);
        return;
      }
      lastGenericAtRef.current = now;
      notifyUserError("unexpectedError", error ?? message, { generic: true });
    };
    const onWindowError = (event: ErrorEvent) => reportUnexpected(event.message ?? "", event.error);
    const onUnhandledRejection = (event: PromiseRejectionEvent) =>
      reportUnexpected(failureDetailText(event.reason), event.reason);

    window.addEventListener(USER_NOTIFICATION_EVENT, onNotification);
    window.addEventListener("error", onWindowError);
    window.addEventListener("unhandledrejection", onUnhandledRejection);
    return () => {
      clearTimer();
      window.removeEventListener(USER_NOTIFICATION_EVENT, onNotification);
      window.removeEventListener("error", onWindowError);
      window.removeEventListener("unhandledrejection", onUnhandledRejection);
    };
  }, [clearTimer, dismiss]);

  if (!notification) return null;
  const cause = notification.causeKey
    ? t[notification.causeKey]
    : notification.cause ? describeFailureCause(t, notification.cause) : null;
  return (
    <div
      className="user-notification-region fixed bottom-5 left-1/2 z-[300] flex max-w-md -translate-x-1/2 items-center gap-3 rounded-xl border border-[var(--tertiary-color)]/40 bg-[var(--ui-surface-3)] px-4 py-3 text-sm text-[var(--on-surface)] shadow-xl"
      role="alert"
      aria-live="assertive"
    >
      <div className="user-notification-text flex min-w-0 flex-col gap-0.5">
        <span className="user-notification-message">{t[notification.messageKey]}</span>
        {cause && (
          <span className="user-notification-cause text-xs text-[var(--on-surface-variant)]">{cause}</span>
        )}
      </div>
      <button
        type="button"
        className="user-notification-close ui-icon-button shrink-0 p-1"
        aria-label={t.close}
        onClick={dismiss}
      >
        <X className="h-4 w-4" aria-hidden="true" />
      </button>
    </div>
  );
}

import type { Translations } from '@/i18n';
import { failureSentence } from '@/lib/failureText';

/**
 * Substitute `{key}` placeholders in a template string with the provided
 * params. Values are coerced via `String(...)` so numbers and strings are both
 * accepted; `null`/`undefined` params are treated as an empty substitution set.
 */
export function formatTemplate(
  template: string,
  params?: Record<string, string | number> | null,
): string {
  let formatted = template;
  for (const [key, value] of Object.entries(params ?? {})) {
    formatted = formatted.split(`{${key}}`).join(String(value));
  }
  return formatted;
}

interface LocalizableStatus {
  state?: string;
  message: string;
  messageKey?: string | null;
  messageParams?: Record<string, string | number> | null;
  error?: string | null;
  /** Host failure kind (`user_failure::FailureKind::code`), preferred over text. */
  failureKind?: string | null;
  failureProvider?: string | null;
}

/**
 * Resolve a localized status message: a known `messageKey` formats its
 * template with `messageParams`. A failed status adds its cause in plain
 * words, headed by `failedHeadline` when the host sent no key; raw host text
 * (such as `NO_API_KEY:groq`) is never shown.
 */
export function localizeMessageKey(
  t: Translations,
  status: LocalizableStatus,
  failedHeadline: string,
): string {
  const key = status.messageKey;
  const keyed = key && key in t
    ? formatTemplate(t[key as keyof Translations], status.messageParams)
    : null;
  if (status.state === 'error') {
    const failure = status.failureKind
      ? { failureKind: status.failureKind, provider: status.failureProvider, message: status.error }
      : status.error || status.message;
    return failureSentence(t, failure, keyed ?? failedHeadline);
  }
  if (keyed) return keyed;
  // Progress prose passes through; an internal marker such as `NO_API_KEY:groq`
  // in a non-error status is still a failure and is worded as one.
  return INTERNAL_MARKER.test(String(status.message ?? '').trim())
    ? failureSentence(t, status.message, failedHeadline)
    : status.message;
}

const INTERNAL_MARKER = /^[A-Z][A-Z0-9_]+(?::[\w.-]*)?$/;

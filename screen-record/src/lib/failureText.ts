import en from '@/i18n/en';
import type { Translations } from '@/i18n';
import { classifyFailure, type FailureCause, type FailureCode } from '@/lib/failureCause';

/**
 * Wording a failure for the user: a headline for what failed, plus the cause
 * in plain localized words when one is known. Raw error text never reaches the
 * screen; callers log it.
 */

const CAUSE_KEYS: Record<FailureCode, keyof Translations> = {
  missing_key: 'failureCauseMissingKey',
  invalid_key: 'failureCauseInvalidKey',
  quota_exhausted: 'failureCauseQuotaExhausted',
  rate_limited: 'failureCauseRateLimited',
  model_unavailable: 'failureCauseModelUnavailable',
  unsupported: 'failureCauseUnsupported',
  provider_disabled: 'failureCauseProviderDisabled',
  bad_response: 'failureCauseBadResponse',
  region_unsupported: 'failureCauseRegionUnsupported',
  input_too_large: 'failureCauseInputTooLarge',
  content_blocked: 'failureCauseContentBlocked',
  offline: 'failureCauseOffline',
  timeout: 'failureCauseTimeout',
  provider_outage: 'failureCauseProviderOutage',
  access_denied: 'failureCauseAccessDenied',
  microphone_unavailable: 'failureCauseMicrophoneUnavailable',
  audio_output_unavailable: 'failureCauseAudioOutputUnavailable',
  disk_full: 'failureCauseDiskFull',
  file_access_denied: 'failureCauseFileAccessDenied',
  download_damaged: 'failureCauseDownloadDamaged',
  file_missing: 'failureCauseFileMissing',
  encoder_unavailable: 'failureCauseEncoderUnavailable',
  gpu_unavailable: 'failureCauseGpuUnavailable',
  unsupported_media: 'failureCauseUnsupportedMedia',
  recorder_closing: 'failureCauseRecorderClosing',
  recording_pending: 'failureCauseRecordingPending',
  recording_active: 'failureCauseRecordingActive',
  export_running: 'failureCauseExportRunning',
};

/** Matches the host's `model_config::provider_full_name`. */
const PROVIDER_NAMES: Record<string, string> = {
  google: 'Gemini', 'gemini-live': 'Gemini', 'google-gtx': 'Google Translate', groq: 'Groq',
  openrouter: 'OpenRouter', nvidia: 'NVIDIA', ollama: 'Ollama', taalas: 'Taalas',
  openai: 'OpenAI', anthropic: 'Anthropic',
};

/** An error whose message is already one of the app's own sentences. */
export class LocalizedError extends Error {
  readonly messageKey: keyof Translations;

  constructor(messageKey: keyof Translations) {
    super(en[messageKey]);
    this.name = 'LocalizedError';
    this.messageKey = messageKey;
  }
}

export interface FailureDescription {
  headline: string;
  cause: string | null;
}

/** Failure wording must render even from a partial catalog; English fills gaps. */
const catalogText = (t: Translations, key: keyof Translations): string => t[key] ?? en[key];

export function describeFailureCause(t: Translations, cause: FailureCause): string {
  const provider = cause.provider
    ? PROVIDER_NAMES[cause.provider] ?? cause.provider
    : catalogText(t, 'failureProviderFallback');
  const text = catalogText(t, CAUSE_KEYS[cause.code]).split('{provider}').join(provider);
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const englishKeyByText = new Map<string, keyof Translations>(
  (Object.keys(en) as Array<keyof Translations>).map((key) => [en[key], key]),
);
const localizedTextSets = new WeakMap<Translations, Set<string>>();

/** Text that already is an app sentence, in the active language. */
function localizedAppText(t: Translations, text: string): string | null {
  let values = localizedTextSets.get(t);
  if (!values) {
    values = new Set(Object.values(t));
    localizedTextSets.set(t, values);
  }
  if (values.has(text)) return text;
  const key = englishKeyByText.get(text);
  return key ? catalogText(t, key) : null;
}

/**
 * The headline and cause for a failure. An app sentence (a `LocalizedError`,
 * or a status message the frontend already localized) is the headline itself;
 * anything else is headed by `fallbackHeadline` with its classified cause.
 */
export function describeFailure(
  t: Translations,
  error: unknown,
  fallbackHeadline: string,
): FailureDescription {
  if (error instanceof LocalizedError) return { headline: catalogText(t, error.messageKey), cause: null };
  const text = error instanceof Error ? error.message : typeof error === 'string' ? error : null;
  const appText = text ? localizedAppText(t, text.trim()) : null;
  if (appText) return { headline: appText, cause: null };
  const cause = classifyFailure(error);
  return { headline: fallbackHeadline, cause: cause ? describeFailureCause(t, cause) : null };
}

/** One line: the headline, then the cause as its own sentence. */
export function failureSentence(t: Translations, error: unknown, fallbackHeadline: string): string {
  const { headline, cause } = describeFailure(t, error, fallbackHeadline);
  if (!cause || cause === headline) return headline;
  if (!headline) return cause;
  return /[.!?。]$/.test(headline) ? `${headline} ${cause}` : `${headline}. ${cause}`;
}

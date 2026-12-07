/**
 * Turning a failure (host rejection, job status error, thrown Error) into a
 * cause kind the UI can word. Structured causes win; text markers remain only
 * for errors that still arrive as strings and mirror the host's
 * `src/user_failure/classify.rs`, so both sides agree on the kind.
 *
 * ```text
 *  { failureKind | kind | code, provider } ─┐
 *  "NO_API_KEY:groq", "HTTP 429 ...", ... ──┼─► FailureCause { code, provider }
 *  Error / { message } / string ────────────┘
 * ```
 */

export const FAILURE_CODES = [
  'missing_key', 'invalid_key', 'quota_exhausted', 'rate_limited', 'model_unavailable',
  'unsupported', 'provider_disabled', 'bad_response', 'region_unsupported', 'input_too_large',
  'content_blocked', 'offline', 'timeout',
  'provider_outage', 'access_denied', 'microphone_unavailable', 'audio_output_unavailable',
  'disk_full', 'file_access_denied', 'download_damaged', 'file_missing', 'encoder_unavailable',
  'gpu_unavailable', 'unsupported_media', 'recorder_closing', 'recording_pending',
  'recording_active', 'export_running',
] as const;

export type FailureCode = typeof FAILURE_CODES[number];

export interface FailureCause {
  code: FailureCode;
  /** Provider key as in the host model catalog ("google", "groq", ...). */
  provider?: string;
}

const isFailureCode = (value: unknown): value is FailureCode =>
  typeof value === 'string' && (FAILURE_CODES as readonly string[]).includes(value);

/** The failure's text for logs and classification; never for display. */
export function failureDetailText(error: unknown): string {
  if (error === null || error === undefined) return '';
  if (typeof error === 'string') return error;
  const isDomException = typeof DOMException !== 'undefined' && error instanceof DOMException;
  if (error instanceof Error || isDomException) {
    const cause = (error as Error & { cause?: unknown }).cause;
    const causeText = cause === undefined || cause === error ? '' : failureDetailText(cause);
    const { name, message } = error as Error;
    const own = name && name !== 'Error' ? `${name}: ${message}` : message;
    return causeText ? `${own}: ${causeText}` : own;
  }
  if (typeof error === 'object') {
    const record = error as Record<string, unknown>;
    for (const field of ['message', 'error', 'detail']) {
      if (typeof record[field] === 'string' && record[field]) return record[field] as string;
    }
    try { return JSON.stringify(error); } catch { return String(error); }
  }
  return String(error);
}

const MEDIA_ERROR_NAMES: Record<number, string> = {
  2: 'MEDIA_ERR_NETWORK', 3: 'MEDIA_ERR_DECODE', 4: 'MEDIA_ERR_SRC_NOT_SUPPORTED',
};

/** A media element error as classifiable text; null when playback was only aborted. */
export function mediaErrorDetail(error: MediaError): string | null {
  const name = MEDIA_ERROR_NAMES[error.code];
  if (!name) return null;
  return error.message ? `${name}: ${error.message}` : name;
}

type Rule = [FailureCode, readonly string[], ((status: number | null) => boolean)?];

/** Ordered: the first matching rule names the cause. */
const RULES: readonly Rule[] = [
  ['missing_key', ['no_api_key', 'api key is not configured', 'api key is missing', 'missing api key']],
  ['invalid_key', ['invalid_api_key', 'api key not valid', 'api_key_invalid', 'api key expired',
    'api_key_expired', 'invalid api key', 'incorrect api key', 'invalid x-api-key'], (s) => s === 401],
  ['provider_disabled', ['provider_disabled']],
  ['region_unsupported', ['user location is not supported', 'not available in your country',
    'unsupported_country', 'region is not supported']],
  ['content_blocked', ['blocked response', 'prohibited_content', 'blocklist', 'content_filter',
    'content filter', 'image_safety', '"safety"', 'reason: safety', 'blockreason']],
  ['quota_exhausted', ['insufficient_quota', 'exceeded your current quota', 'check your plan and billing',
    'payment required', 'insufficient credit', 'out of credits', 'credit balance is too low',
    'insufficient funds', 'resource_exhausted', 'quota exceeded', 'quota_exceeded', 'spending limit'],
  (s) => s === 402],
  ['input_too_large', ['provider_request_limit', 'request too large', 'payload too large',
    'request entity too large', 'context_length_exceeded', 'maximum context length',
    'too many tokens', 'local byte limit', 'file too large'], (s) => s === 413],
  ['rate_limited', ['model_rate_limit_cooldown', 'rate limit', 'rate_limit', 'too many requests'],
    (s) => s === 429],
  ['unsupported', ['search_unsupported', 'search_requires_explicit_opt_in',
    'search_structured_output_unsupported', 'structured_output_unsupported']],
  ['file_missing', ['not found at', 'source missing', 'no such file', 'cannot find the file',
    'cannot find the path', 'os error 2)', 'os error 3)']],
  ['model_unavailable', ['model_unavailable', 'model config not found', 'model_not_found',
    'model not found', 'is not found for api version', 'not supported for bidigeneratecontent',
    'not supported for generatecontent', 'decommissioned'], (s) => s === 404],
  ['access_denied', ['permission_denied', 'permission denied'], (s) => s === 403],
  ['disk_full', ['no space left', 'disk full', 'not enough space', 'os error 112', '0x80070070',
    'quotaexceedederror']],
  ['file_access_denied', ['being used by another process', 'os error 32', 'access is denied', 'os error 5)']],
  ['download_damaged', ['pinned digest', 'checksum', 'download ended at byte', 'archive contains an undeclared']],
  ['recorder_closing', ['recorder_closing', 'recorder is closing']],
  ['recording_pending', ['recording_pending', 'waiting to be saved', 'interrupted recording',
    'failed recording still needs attention']],
  ['recording_active', ['recording_active', 'recording is already active']],
  ['export_running', ['export_running', 'export already in progress']],
  ['microphone_unavailable', ['no input device', 'no default input device', 'microphone']],
  ['audio_output_unavailable', ['no output device', 'no default output device', 'no audio output']],
  ['unsupported_media', ['unsupported format', 'unsupported codec', 'format not supported',
    'media_err_src_not_supported', 'media_err_decode', 'could not decode', 'invalid data found']],
  ['gpu_unavailable', ['gpu', 'wgpu', 'graphics adapter', 'device lost', 'dxgi_error_device', 'direct3d']],
  ['encoder_unavailable', ['encoder', 'nvenc', 'ffmpeg', 'codec', 'mft', 'media foundation', '0xc00d']],
  ['offline', ['provider_transport_unavailable', 'no such host', 'host not found',
    'failed to lookup address', 'could not resolve', 'name or service not known',
    'network is unreachable', 'network unreachable', 'connection refused', 'failed to fetch',
    'os error 11001', 'os error 10051', 'os error 10065']],
  ['timeout', ['timed out', 'timeout', 'deadline exceeded', 'deadline_exceeded'],
    (s) => s === 408 || s === 504],
  ['provider_outage', ['overloaded', 'service unavailable', '"unavailable"', 'internal server error',
    'bad gateway', '(code 1011)'], (s) => s !== null && s >= 500 && s <= 599],
  ['bad_response', ['provider_response_invalid', 'empty_model_response']],
];

/** An HTTP status only where the text says it is one ("limit: 250" is not). */
function httpStatus(text: string): number | null {
  const match = /(?:http |status code |status: |http error: )(\d{3})(?!\d)/.exec(text);
  const status = match ? Number(match[1]) : null;
  return status !== null && status >= 400 && status <= 599 ? status : null;
}

const PROVIDER_NEEDLES: ReadonlyArray<[string, string]> = [
  ['generativelanguage', 'google'], ['gemini', 'google'], ['groq', 'groq'],
  ['openrouter', 'openrouter'], ['nvidia', 'nvidia'], ['taalas', 'taalas'],
  ['ollama', 'ollama'], ['openai', 'openai'], ['anthropic', 'anthropic'],
];

function providerFromText(text: string): string | undefined {
  const marker = /(?:no_api_key|invalid_api_key|provider_disabled):\s*([a-z0-9_-]+)/.exec(text);
  if (marker) return marker[1] === 'gemini' ? 'google' : marker[1];
  return PROVIDER_NEEDLES.find(([needle]) => text.includes(needle))?.[1];
}

function structuredCause(error: unknown): FailureCause | null {
  if (!error || typeof error !== 'object' || error instanceof Error) return null;
  const record = error as Record<string, unknown>;
  const code = [record.failureKind, record.kind, record.code].find(isFailureCode);
  if (!code) return null;
  const provider = typeof record.provider === 'string' && record.provider ? record.provider : undefined;
  return provider ? { code, provider } : { code };
}

/** The cause of a failure, or null when nothing in it names one. */
export function classifyFailure(error: unknown): FailureCause | null {
  const structured = structuredCause(error);
  if (structured) return structured;
  const text = failureDetailText(error).toLowerCase();
  if (!text) return null;
  if (isFailureCode(text.trim())) return { code: text.trim() as FailureCode };
  const status = httpStatus(text);
  const rule = RULES.find(([, markers, statusMatches]) =>
    markers.some((marker) => text.includes(marker)) || (statusMatches?.(status) ?? false));
  if (!rule) return null;
  const provider = providerFromText(text);
  return provider ? { code: rule[0], provider } : { code: rule[0] };
}

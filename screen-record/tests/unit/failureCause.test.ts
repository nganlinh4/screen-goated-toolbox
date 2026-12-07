import { describe, expect, it } from "vitest";
import en from "@/i18n/en";
import ko from "@/i18n/ko";
import { classifyFailure, failureDetailText, mediaErrorDetail } from "@/lib/failureCause";
import { describeFailureCause, failureSentence, LocalizedError } from "@/lib/failureText";
import { localizeMessageKey } from "@/lib/statusFormat";
import { getExportFailureMessage } from "@/hooks/exportHookUtils";

describe("classifyFailure", () => {
  it.each([
    ["NO_API_KEY:groq", { code: "missing_key", provider: "groq" }],
    ["INVALID_API_KEY:gemini", { code: "invalid_key", provider: "google" }],
    ["Gemini HTTP 429: You exceeded your current quota, please check your plan", { code: "quota_exhausted", provider: "google" }],
    ["{\"error\":{\"status\":\"RESOURCE_EXHAUSTED\"}}", { code: "quota_exhausted" }],
    ["Groq HTTP 429: slow down", { code: "rate_limited", provider: "groq" }],
    ["error sending request: failed to lookup address information", { code: "offline" }],
    ["HRESULT 0x80070070", { code: "disk_full" }],
    ["There is not enough space on the disk. (os error 112)", { code: "disk_full" }],
    ["The process cannot access the file because it is being used by another process. (os error 32)", { code: "file_access_denied" }],
    ["Source video not found at C:/clips/a.mp4", { code: "file_missing" }],
    ["Could not start GPU initialization: adapter missing", { code: "gpu_unavailable" }],
    ["FFmpeg GIF export failed: exit 1", { code: "encoder_unavailable" }],
    ["Export already in progress", { code: "export_running" }],
    ["Recorder is closing; reopen it before starting a recording", { code: "recorder_closing" }],
    ["A recording is still waiting to be saved", { code: "recording_pending" }],
    ["PROVIDER_DISABLED:groq", { code: "provider_disabled", provider: "groq" }],
    ["SEARCH_UNSUPPORTED: the model has no web search", { code: "unsupported" }],
    ["EMPTY_MODEL_RESPONSE: no text returned", { code: "bad_response" }],
  ])("names the cause of %s", (raw, expected) => {
    expect(classifyFailure(raw)).toEqual(expected);
  });

  it("prefers a structured kind from the host over its text", () => {
    expect(classifyFailure({ failureKind: "quota_exhausted", provider: "groq", message: "boom" }))
      .toEqual({ code: "quota_exhausted", provider: "groq" });
  });

  it("does not read numbers inside a provider message as an HTTP status", () => {
    expect(classifyFailure("Daily limit: 429 items processed")).toBeNull();
  });

  it("returns null when nothing names a cause", () => {
    expect(classifyFailure("something odd happened")).toBeNull();
    expect(classifyFailure(undefined)).toBeNull();
  });

  it("follows an error's cause chain and keeps non-generic error names", () => {
    const inner = new DOMException("The quota has been exceeded.", "QuotaExceededError");
    const outer = Object.assign(new Error("Could not save"), { cause: inner });
    expect(failureDetailText(outer)).toContain("QuotaExceededError");
    expect(classifyFailure(outer)).toEqual({ code: "disk_full" });
  });

  it("describes media element errors and ignores aborted playback", () => {
    expect(mediaErrorDetail({ code: 4, message: "" } as MediaError)).toBe("MEDIA_ERR_SRC_NOT_SUPPORTED");
    expect(classifyFailure(mediaErrorDetail({ code: 3, message: "bad frame" } as MediaError)))
      .toEqual({ code: "unsupported_media" });
    expect(mediaErrorDetail({ code: 1, message: "aborted" } as MediaError)).toBeNull();
  });
});

describe("failure wording", () => {
  it("words credential causes with the provider's display name in every language", () => {
    expect(describeFailureCause(en, { code: "missing_key", provider: "groq" }))
      .toBe("No API key for Groq. Add it in Settings.");
    expect(describeFailureCause(ko, { code: "invalid_key", provider: "google" })).toContain("Gemini");
    expect(describeFailureCause(en, { code: "offline" })).toBe("Can't reach the provider. Check your internet connection.");
  });

  it("never shows raw internal tokens", () => {
    const line = failureSentence(en, "NO_API_KEY:groq", en.subtitleStatusFailed);
    expect(line).toBe("Subtitle generation failed. No API key for Groq. Add it in Settings.");
    expect(failureSentence(en, "panic at 0x1234 stack trace", en.subtitleStatusFailed)).toBe(en.subtitleStatusFailed);
  });

  it("keeps app sentences, translating ones raised in English", () => {
    expect(failureSentence(ko, new LocalizedError("audioImportRecorderClosing"), ko.audioImportFailed))
      .toBe(ko.audioImportRecorderClosing);
    expect(failureSentence(ko, en.subtitleStatusSourceChanged, ko.subtitleStatusFailed))
      .toBe(ko.subtitleStatusSourceChanged);
  });
});

describe("localizeMessageKey", () => {
  it("classifies a failed host status that has no message key", () => {
    const status = { state: "error", message: "NO_API_KEY:groq", error: "NO_API_KEY:groq", messageKey: null };
    expect(localizeMessageKey(ko, status, ko.subtitleStatusFailed))
      .toBe(`${ko.subtitleStatusFailed}. ${describeFailureCause(ko, { code: "missing_key", provider: "groq" })}`);
  });

  it("adds the cause to a keyed failure headline", () => {
    const status = {
      state: "error",
      message: "Gemini HTTP 429 RESOURCE_EXHAUSTED",
      error: "Gemini HTTP 429 RESOURCE_EXHAUSTED",
      messageKey: "subtitleTranslationStatusFailed",
    };
    expect(localizeMessageKey(en, status, en.subtitleTranslationStatusFailed))
      .toBe("Subtitle translation failed. Gemini quota is used up. Wait a minute, or check your plan and billing with Gemini.");
  });

  it("prefers the host's failure kind on a failed status", () => {
    const status = {
      state: "error", message: "boom", error: "boom", messageKey: "subtitleStatusFailed",
      failureKind: "offline", failureProvider: "groq",
    };
    expect(localizeMessageKey(en, status, en.subtitleStatusFailed))
      .toBe("Subtitle generation failed. Can't reach Groq. Check your internet connection.");
  });

  it("passes unkeyed progress prose through but words an internal marker", () => {
    const running = (message: string) => ({ state: "running", message, messageKey: null });
    expect(localizeMessageKey(en, running("Transcribing microphone audio"), en.subtitleStatusFailed))
      .toBe("Transcribing microphone audio");
    expect(localizeMessageKey(en, running("NO_API_KEY:groq"), en.subtitleStatusFailed))
      .toBe("Subtitle generation failed. No API key for Groq. Add it in Settings.");
  });

  it("formats keyed progress messages unchanged", () => {
    expect(localizeMessageKey(en, { state: "running", message: "x", messageKey: "subtitleStatusQueued" }, en.subtitleStatusFailed))
      .toBe(en.subtitleStatusQueued);
  });
});

describe("getExportFailureMessage", () => {
  it.each([
    ["Write failed: 0x80070070", en.failureCauseDiskFull],
    ["Output file is being used by another process", en.failureCauseFileAccessDenied],
    ["NVENC encoder session failed", en.failureCauseEncoderUnavailable],
    ["GPU buffer map failed: lost", en.failureCauseGpuUnavailable],
    ["Export already in progress", en.failureCauseExportRunning],
    ["thread 'export' panicked at src/x.rs:12", en.exportUnknownFailure],
  ])("explains %s in plain words", (raw, expected) => {
    expect(getExportFailureMessage(en, new Error(raw))).toBe(expected);
  });
});

describe("host causes without a provider-specific headline", () => {
  it.each(["unsupported", "provider_disabled", "bad_response"] as const)("words %s in every language", (code) => {
    for (const t of [en, ko]) {
      const text = describeFailureCause(t, { code, provider: "groq" });
      expect(text).not.toMatch(/[_{}]/);
      expect(text.length).toBeGreaterThan(0);
    }
    expect(classifyFailure({ failureKind: code, message: "raw" })).toEqual({ code });
  });
});

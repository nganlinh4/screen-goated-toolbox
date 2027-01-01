import { useTtsState } from "./state";
import { ttsApi } from "./ipc";
import { S2SPanel } from "./Modes";
import {
  Card,
  FormRow,
  NumberRange,
  Select,
  SmallButton,
  SpeedRadios,
} from "./components";
import type {
  CatalogOption,
  TtsMethod,
  TtsMode,
} from "./types";
import { MaterialSymbol } from "./MaterialSymbol";

/** Top-level switcher — picks the right panel by mode/method. */
export function ProviderPanel({ forceMode }: { forceMode?: TtsMode } = {}) {
  const s = useTtsState();
  const mode = forceMode ?? s.mode;
  if (mode === "SpeechToSpeech") return <S2SPanel />;
  switch (s.method as TtsMethod) {
    case "GeminiLive":
      return <GeminiPanel />;
    case "EdgeTTS":
      return <EdgePanel />;
    case "GoogleTranslate":
      return <GooglePanel />;
  }
}

// ----------------------------------------------------------------------------
// Per-provider panels
// ----------------------------------------------------------------------------

function GeminiPanel() {
  const s = useTtsState();
  const g = s.gemini;
  return (
    <Card title={s.strings.methodGemini} className="tts-panel-gemini">
      <FormRow label={s.strings.geminiModelLabel}>
        <Select
          value={g.model}
          options={s.catalogs.geminiModels}
          onChange={(model) => void ttsApi.patchGemini({ model })}
        />
      </FormRow>
      <FormRow label={s.strings.referenceVoice}>
        <div className="grid grid-cols-[1fr_auto] gap-2">
          <Select
            value={g.voice}
            options={s.catalogs.geminiVoices.map((v) => ({
              value: v.value,
              label: `${v.label} (${v.gender})`,
            }))}
            onChange={(voice) => void ttsApi.patchGemini({ voice })}
          />
          <SmallButton onClick={() => void ttsApi.previewVoice(g.voice)}>
            {s.strings.preview}
          </SmallButton>
        </div>
      </FormRow>
      <FormRow label={s.strings.speedLabel}>
        <SpeedRadios
          value={g.speed}
          onChange={(speed) => void ttsApi.patchGemini({ speed })}
          strings={s.strings}
        />
      </FormRow>
      <div className="tts-gemini-instruction-field flex flex-col gap-1.5">
        <label className="text-xs font-medium text-muted">
          {s.strings.instructionsLabel}
        </label>
        <textarea
          value={g.instruction}
          placeholder={s.strings.instructionsHint}
          onChange={(ev) =>
            void ttsApi.patchGemini({ instruction: ev.target.value })
          }
          className="tts-gemini-instruction min-h-[52px] w-full resize-none rounded-md bg-surface px-2.5 py-2 text-xs leading-relaxed text-fg outline-hidden transition focus:ring-2 focus:ring-accent/25"
        />
      </div>
      <FormRow label={s.strings.voicePerLanguage}>
        <div className="tts-gemini-conditions flex flex-col gap-1.5">
          {g.conditions.map((c, idx) => (
            <div
              key={`${c.language}-${idx}`}
              className="tts-gemini-condition-row grid grid-cols-[112px_1fr_24px] items-center gap-2 rounded-md bg-surface px-2 py-1.5"
            >
              <span className="tts-condition-lang truncate text-xs font-medium text-muted">
                {c.name || c.language}
              </span>
              <input
                value={c.instruction}
                onChange={(ev) => {
                  const next = g.conditions.map((item, i) =>
                    i === idx
                      ? { ...item, instruction: ev.target.value }
                      : item,
                  );
                  void ttsApi.patchGemini({ conditions: next });
                }}
                className="min-w-0 rounded-md bg-surface-soft px-2 py-1 text-xs text-fg outline-hidden transition focus:ring-2 focus:ring-accent/25"
              />
              <button
                onClick={() =>
                  void ttsApi.patchGemini({
                    conditions: g.conditions.filter((_, i) => i !== idx),
                  })
                }
                className="tts-condition-remove text-muted hover:text-danger"
                aria-label="Remove"
              >
                ×
              </button>
            </div>
          ))}
          <Select
            value=""
            placeholder={s.strings.addLanguage + "…"}
            options={s.catalogs.geminiInstructionLanguages.filter(
              (lang) => !g.conditions.some((c) => c.language === lang.value),
            )}
            onChange={(language) => {
              if (!language) return;
              const found = s.catalogs.geminiInstructionLanguages.find(
                (lang) => lang.value === language,
              );
              void ttsApi.patchGemini({
                conditions: [
                  ...g.conditions,
                  {
                    language,
                    name: found?.label ?? language,
                    instruction: "",
                  },
                ],
              });
            }}
          />
        </div>
      </FormRow>
    </Card>
  );
}

function EdgePanel() {
  const s = useTtsState();
  const e = s.edge;
  return (
    <Card
      title={s.strings.methodEdge}
      className="tts-panel-edge"
      action={
        <SmallButton onClick={() => void ttsApi.resetProvider("edge")}>
          {s.strings.reset}
        </SmallButton>
      }
    >
      <FormRow label={s.strings.pitchLabel}>
        <NumberRange
          value={e.pitch}
          min={-50}
          max={50}
          step={1}
          suffix=" Hz"
          onChange={(pitch) => void ttsApi.patchEdge({ pitch })}
        />
      </FormRow>
      <FormRow label={s.strings.rateLabel}>
        <NumberRange
          value={e.rate}
          min={-50}
          max={100}
          step={1}
          suffix="%"
          onChange={(rate) => void ttsApi.patchEdge({ rate })}
        />
      </FormRow>
      <VoicePerLanguage
        voices={e.voices}
        voicesByLanguage={s.catalogs.edgeVoicesByLanguage}
        availableLanguages={s.catalogs.edgeAvailableLanguages}
        onChange={(voices) => void ttsApi.patchEdge({ voices })}
      />
    </Card>
  );
}

function GooglePanel() {
  const s = useTtsState();
  return (
    <Card title={s.strings.methodGoogle} className="tts-panel-google">
      <FormRow label={s.strings.speedLabel}>
        <SpeedRadios
          value={s.google.speed}
          onChange={(speed) => void ttsApi.patchGoogle({ speed })}
          strings={s.strings}
        />
      </FormRow>
    </Card>
  );
}

type VoicePerLanguageEntry = { language: string; voice: string };

function VoicePerLanguage({
  voices,
  voicesByLanguage,
  availableLanguages,
  onChange,
}: {
  voices: VoicePerLanguageEntry[];
  voicesByLanguage: Record<string, CatalogOption[]>;
  availableLanguages: CatalogOption[];
  onChange: (next: VoicePerLanguageEntry[]) => void;
}) {
  const s = useTtsState();
  return (
    <div
      className="tts-voice-grid tts-voice-grid-edge flex flex-col gap-1.5"
    >
      <div className="tts-voice-grid-title text-xs font-medium uppercase tracking-wide text-muted">
        {s.strings.voicePerLanguage}
      </div>
      <ul className="tts-voice-list flex max-h-44 flex-col gap-1 overflow-y-auto">
        {voices.map((v) => {
          const opts = voicesByLanguage[v.language] ?? [];
          return (
            <li
              key={v.language}
              className="tts-voice-row grid grid-cols-[72px_1fr_auto_24px] items-center gap-2 rounded-md bg-surface px-2 py-1.5"
            >
              <span className="tts-voice-lang font-mono text-xs text-muted">
                {v.language}
              </span>
              <Select
                value={v.voice}
                options={opts}
                onChange={(voice) =>
                  onChange(
                    voices.map((x) =>
                      x.language === v.language ? { ...x, voice } : x,
                    ),
                  )
                }
              />
              <SmallButton onClick={() => void ttsApi.previewVoice(v.voice)}>
                {s.strings.preview}
              </SmallButton>
              <button
                onClick={() =>
                  onChange(voices.filter((x) => x.language !== v.language))
                }
                className="tts-voice-remove text-muted hover:text-danger"
                aria-label="Remove"
              >
                <MaterialSymbol name="close" className="h-3.5 w-3.5" />
              </button>
            </li>
          );
        })}
      </ul>
      <AddLanguageRow
        languages={availableLanguages.filter(
          (l) => !voices.some((v) => v.language === l.value),
        )}
        onAdd={(language) => {
          const opts = voicesByLanguage[language] ?? [];
          onChange([...voices, { language, voice: opts[0]?.value ?? "" }]);
        }}
      />
    </div>
  );
}

function AddLanguageRow({
  languages,
  onAdd,
}: {
  languages: CatalogOption[];
  onAdd: (lang: string) => void;
}) {
  const s = useTtsState();
  if (languages.length === 0) return null;
  return (
    <div className="tts-add-language grid grid-cols-[1fr_auto] gap-2">
      <Select
        value=""
        placeholder={s.strings.addLanguage + "…"}
        options={languages}
        onChange={(language) => {
          if (language) onAdd(language);
        }}
      />
    </div>
  );
}

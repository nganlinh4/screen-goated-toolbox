import { useState } from "react";
import { ttsApi } from "./ipc";
import { useTtsState } from "./state";

const failure = {
  en: "Couldn’t clear clips. Try again.",
  vi: "Không thể xóa các đoạn âm thanh. Hãy thử lại.",
  ko: "클립을 삭제할 수 없습니다. 다시 시도하세요.",
};

export function RecentControls() {
  const { uiLanguage, strings, player } = useTtsState();
  const [clearing, setClearing] = useState(false);
  const [failed, setFailed] = useState(false);
  const count = player.recent.length;
  const clear = async () => {
    if (clearing || !count) return;
    setClearing(true);
    setFailed(false);
    try {
      await ttsApi.clearRecent();
    } catch {
      setFailed(true);
    } finally {
      setClearing(false);
    }
  };

  return (
    <div className="tts-recent-controls flex flex-wrap items-center gap-x-2 gap-y-1">
      <div className="tts-recent-title mr-auto text-xs font-semibold text-muted">
        {strings.recent} · {count}
      </div>
      <button
        type="button"
        className="tts-recent-clear min-h-6 text-xs text-muted transition hover:text-danger disabled:opacity-40"
        disabled={!count || clearing}
        onClick={clear}
      >
        {strings.clearRecent}
      </button>
      {failed && count > 0 && (
        <span className="tts-clear-error w-full text-xs text-danger" role="alert">
          {failure[uiLanguage === "ko" || uiLanguage === "vi" ? uiLanguage : "en"]}
        </span>
      )}
    </div>
  );
}

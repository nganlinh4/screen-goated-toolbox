use crate::gui::locale::ScreenTranslateLocaleText;

pub(super) const fn get() -> ScreenTranslateLocaleText {
    ScreenTranslateLocaleText {
        screen_translate_subtitle_mode: "영화/게임 자막 번역 모드",
        screen_translate_subtitle_description: "이 영역에 나타나는 글자를 자동으로 번역합니다.",
        screen_translate_subtitle_toggle_hint: "{hotkey} 키로 영역 상자 표시/숨기기",
        screen_translate_subtitle_quit: "종료",
        screen_translate_subtitle_display_changed: "디스플레이가 변경되어 자막 번역이 중지되었습니다. 다시 시작하려면 영역을 다시 선택하세요.",
        screen_translate_show_glow_box: "글로우 박스 애니메이션 표시",
        screen_translate_btn: "화면 번역",
        screen_translate_short_btn: "화면 번역",
        screen_translate_title: "화면 번역",
        screen_translate_intro: "영역을 그리거나 저장된 영역을 사용해 글자를 원래 위치에서 번역합니다.",
        screen_translate_target_label: "번역 언어",
        screen_translate_recognition_label: "인식 · PP-OCRv6 + PP-DocLayoutV3",
        screen_translate_recognition_hint: "다국어 텍스트를 읽고 레이아웃을 참고해 관련된 줄을 묶어 번역합니다.",
        screen_translate_setup_hint: "필요한 인식 구성 요소를 다운로드하고, 이 기능을 사용할 때 불러옵니다. 진행 상황은 화면에 표시됩니다.",
        screen_translate_restore_label: "설정 초기화",
        screen_translate_restore_hint: "언어, 모델, 번역 지침, 불투명도와 캡처 영역을 초기화합니다. 모든 단축키 목록은 유지합니다.",
        screen_translate_model_label: "번역 모델",
        screen_translate_model_fallback_hint: "선택한 모델을 사용할 수 없거나 오류가 나면 텍스트 → 텍스트 우선순위 목록을 사용합니다.",
        screen_translate_prompt_label: "원하면 번역 프롬프트를 조정하세요",
        screen_translate_prompt_hint: "문체나 용어를 지정하세요. {target_language}는 선택한 언어로 바뀌며, 텍스트 배치는 자동으로 처리됩니다.",
        screen_translate_opacity_label: "기본 오버레이 불투명도",
        screen_translate_opacity_hint: "새 번역에 적용됩니다. 표시 중인 번역의 불투명도는 해당 오버레이에서 조절하세요.",
        screen_translate_hotkey_label: "영역 그리기 단축키",
        screen_translate_fullscreen_hotkey_label: "전체 화면 번역 단축키",
        screen_translate_adjust_region: "영역 조정",
        screen_translate_fullscreen_hint: "저장한 영역을 바로 번역합니다. 기본값은 포인터가 있는 화면 전체입니다. 8개 핸들로 조정하고 체크 버튼으로 저장하거나 Esc로 취소하세요.",
        screen_translate_hotkey_empty: "설정된 단축키 없음",
        screen_translate_locating: "선택 영역을 읽고 번역하는 중…",
        screen_translate_preparing: "첫 실행 준비 중...",
        screen_translate_no_text: "번역할 텍스트를 찾지 못했습니다",
        screen_translate_unchanged: "번역 결과가 화면의 글자와 같습니다",
        screen_translate_error: "번역 실패",
        screen_translate_capture_failed: ("화면을 캡처할 수 없습니다", "다시 시도해 주세요."),
        screen_translate_reader_failed: (
            "텍스트 인식기를 시작할 수 없습니다",
            "다시 시도해 주세요. 계속 실패하면 다운로드한 도구에서 화면 번역을 제거한 뒤 다시 다운로드하세요.",
        ),
        screen_translate_reading_failed: (
            "화면의 텍스트를 읽을 수 없습니다",
            "다시 시도해 주세요.",
        ),
        screen_translate_no_model: (
            "사용할 수 있는 번역 모델이 없습니다",
            "설정에서 API 키를 추가하거나 제공업체를 켠 뒤 번역 모델을 선택해 주세요.",
        ),
        screen_translate_layout_changed: ("화면 배치가 바뀌었습니다", "다시 시도해 주세요."),
        screen_translate_display_missing: (
            "저장된 디스플레이가 연결되어 있지 않습니다",
            "영역 조정을 열어 영역을 다시 선택해 주세요.",
        ),
        screen_translate_selection_busy: (
            "다른 화면 선택이 열려 있습니다",
            "완료하거나 취소한 뒤 다시 시도해 주세요.",
        ),
        screen_translate_editor_closed: (
            "영역 편집기가 예기치 않게 닫혔습니다",
            "영역 조정을 다시 열어 주세요.",
        ),
        screen_translate_display_failed: ("번역을 표시할 수 없습니다", "다시 시도해 주세요."),
        screen_translate_partial_fmt: (
            "텍스트 {total}개 중 {n}개를 번역하지 못했습니다",
            "해당 부분은 원래 텍스트를 유지합니다.",
        ),
    }
}

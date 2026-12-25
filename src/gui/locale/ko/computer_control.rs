use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        orb_unavailable_title: "컴퓨터 제어 오브를 표시하지 못했습니다",
        microphone_typing_hint: "오브를 클릭하면 명령을 입력할 수 있습니다.",
        audio_text_only_hint: "응답은 텍스트로만 표시됩니다.",
        command_too_long: (
            "명령이 너무 깁니다",
            "입력하는 명령은 {limit}자 이내로 작성해 주세요.",
        ),
        resting: "듣고 있어요",
        watching: "지켜보고 있어요",
        browser_extension_unused: (
            "브라우저 확장 프로그램이 더 이상 필요하지 않습니다",
            "컴퓨터 제어는 이제 확장 프로그램 없이 작동합니다. 브라우저의 확장 프로그램 페이지에서 SGT Browser Use를 삭제해 주세요.",
        ),
    }
}

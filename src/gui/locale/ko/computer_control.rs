use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        engine_failed_title: "컴퓨터 제어 엔진을 시작하지 못했습니다",
        orb_unavailable_title: "컴퓨터 제어 오브를 표시하지 못했습니다",
        microphone_typing_hint: "오브를 클릭하면 명령을 입력할 수 있습니다.",
        audio_text_only_hint: "응답은 텍스트로만 표시됩니다.",
        integrations_failed: (
            "일부 통합이 연결되지 않았습니다",
            "이번 세션에서는 {names}을(를) 사용할 수 없습니다. 다운로드한 도구에서 확인하세요.",
        ),
        browser_not_connected: (
            "브라우저 확장 프로그램이 연결되지 않았습니다",
            "SGT 확장 프로그램이 다시 연결되면 브라우저 도구를 사용할 수 있습니다. 브라우저를 열어 다시 연결해 주세요.",
        ),
        action_uncertain: (
            "작업이 이미 실행되었을 수 있습니다",
            "컴퓨터 제어가 시작한 작업의 결과를 확인하지 못했습니다. 계속하기 전에 해당 앱이나 파일을 확인해 주세요.",
        ),
        command_busy: (
            "컴퓨터 제어가 아직 작업 중입니다",
            "현재 명령이 끝난 후 다시 시도해 주세요.",
        ),
        command_too_long: (
            "명령이 너무 깁니다",
            "입력하는 명령은 {limit}자 이내로 작성해 주세요.",
        ),
    }
}

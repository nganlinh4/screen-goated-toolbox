use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        start_text_only: "텍스트 전용 시작",
        gui_only: "GUI 테스트",
        gui_only_hint: "음성 없이 텍스트로만 명령합니다. 생성된 프로그램을 실행하지 않고 화면의 컨트롤만 사용합니다.",
        stop_task: "작업 중지",
        end_session: "세션 종료",
        text_only_mode: "텍스트 전용",
        text_ready: "오브를 클릭해 입력하세요",
        command_running: "실행 중",
        command_done: "완료",
        command_needs_user: "입력 필요",
        command_problem: "실패",
        command_stopped: "중지됨",
        command_unverified: "확인되지 않음",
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

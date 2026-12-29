use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        start_text_only: "Chỉ dùng văn bản",
        gui_only: "Thử GUI",
        gui_only_hint: "Chỉ nhập văn bản. Dùng giao diện mà không chạy chương trình do AI tạo.",
        stop_task: "Dừng tác vụ",
        end_session: "Kết thúc phiên",
        text_only_mode: "Chỉ văn bản",
        text_ready: "Nhấp vào quả cầu để gõ lệnh",
        command_running: "Đang chạy",
        command_done: "Hoàn tất",
        command_needs_user: "Cần phản hồi",
        command_problem: "Thất bại",
        command_stopped: "Đã dừng",
        command_unverified: "Chưa xác minh",
        orb_unavailable_title: "Không thể hiển thị quả cầu Điều khiển máy tính",
        microphone_typing_hint: "Bạn vẫn có thể gõ lệnh: nhấp vào quả cầu.",
        audio_text_only_hint: "Câu trả lời chỉ hiển thị dạng văn bản.",
        command_too_long: ("Lệnh quá dài", "Lệnh gõ phải ngắn hơn {limit} ký tự."),
        resting: "Mình đang nghe",
        watching: "Mình đang canh giúp bạn",
        browser_extension_unused: (
            "Không cần tiện ích trình duyệt nữa",
            "Điều khiển máy tính nay chạy không cần tiện ích. Hãy xóa SGT Browser Use trong trang tiện ích của trình duyệt.",
        ),
    }
}

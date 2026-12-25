use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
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

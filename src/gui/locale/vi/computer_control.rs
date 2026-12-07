use crate::gui::locale::ComputerControlLocaleText;

pub(super) fn get() -> ComputerControlLocaleText {
    ComputerControlLocaleText {
        engine_failed_title: "Không thể khởi động bộ máy Điều khiển máy tính",
        orb_unavailable_title: "Không thể hiển thị quả cầu Điều khiển máy tính",
        microphone_typing_hint: "Bạn vẫn có thể gõ lệnh: nhấp vào quả cầu.",
        audio_text_only_hint: "Câu trả lời chỉ hiển thị dạng văn bản.",
        integrations_failed: (
            "Một số tích hợp chưa kết nối",
            "{names} sẽ không dùng được trong phiên này. Hãy kiểm tra trong Công cụ.",
        ),
        browser_not_connected: (
            "Tiện ích trình duyệt chưa kết nối",
            "Công cụ trình duyệt sẽ hoạt động lại khi tiện ích SGT kết nối lại. Hãy mở trình duyệt để kết nối lại.",
        ),
        action_uncertain: (
            "Một thao tác có thể đã được thực hiện",
            "Điều khiển máy tính không xác định được kết quả của một thao tác đã bắt đầu. Hãy kiểm tra ứng dụng hoặc tệp liên quan trước khi tiếp tục.",
        ),
        command_busy: (
            "Điều khiển máy tính vẫn đang bận",
            "Hãy đợi lệnh hiện tại hoàn tất rồi thử lại.",
        ),
        command_too_long: ("Lệnh quá dài", "Lệnh gõ phải ngắn hơn {limit} ký tự."),
    }
}

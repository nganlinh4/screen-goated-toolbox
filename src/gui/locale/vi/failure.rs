use crate::gui::locale::FailureLocaleText;

pub(super) const fn get() -> FailureLocaleText {
    FailureLocaleText {
        missing_key: (
            "Chưa có API key của {provider}",
            "Hãy nhập API key của {provider} trong Cài đặt.",
        ),
        invalid_key: (
            "{provider} từ chối API key",
            "Hãy kiểm tra key trong Cài đặt. Key có thể bị nhập sai, hết hạn hoặc đã bị thu hồi.",
        ),
        quota_exhausted: (
            "Đã hết hạn mức {provider}",
            "Gói của bạn đã dùng hết số yêu cầu cho phép. Hãy chờ một phút, hoặc kiểm tra gói và thanh toán với {provider}.",
        ),
        rate_limited: (
            "{provider} đang giới hạn yêu cầu",
            "Có quá nhiều yêu cầu cùng lúc. Hãy chờ vài giây rồi thử lại.",
        ),
        model_unavailable: (
            "{target} không khả dụng",
            "Mô hình này đã bị gỡ, hoặc key của bạn không dùng được. Hãy chọn mô hình khác.",
        ),
        local_model_missing: (
            "{target} chưa được cài trong Ollama",
            "Hãy tải mô hình bằng Ollama, hoặc chọn mô hình khác.",
        ),
        unsupported: (
            "{target} không làm được yêu cầu của bước này",
            "Mô hình không hỗ trợ tính năng mà bước này dùng, ví dụ tìm kiếm web. Hãy chọn mô hình khác cho bước này.",
        ),
        provider_disabled: (
            "{provider} đang bị tắt trong Cài đặt",
            "Hãy bật lại trong Cài đặt, hoặc chọn mô hình của nhà cung cấp khác.",
        ),
        rate_limited_until: (
            "{target} đang bị giới hạn yêu cầu",
            "Có thể dùng lại {wait}. Trong lúc đó hãy chọn mô hình khác.",
        ),
        paused_until: (
            "{target} tạm nghỉ sau các lỗi gần đây",
            "Có thể dùng lại {wait}.",
        ),
        region_unsupported: (
            "{provider} không hỗ trợ khu vực của bạn",
            "Hãy chọn mô hình của nhà cung cấp khác.",
        ),
        input_too_large: (
            "Dữ liệu quá lớn cho {target}",
            "Hãy dùng văn bản ngắn hơn, ảnh nhỏ hơn hoặc âm thanh ngắn hơn.",
        ),
        content_blocked: (
            "{provider} đã chặn yêu cầu này",
            "Bộ lọc an toàn của nhà cung cấp đã từ chối nội dung này.",
        ),
        offline: (
            "Không kết nối được {provider}",
            "Hãy kiểm tra kết nối internet.",
        ),
        connection_lost: (
            "Mất kết nối với {provider}",
            "Kết nối bị ngắt giữa chừng. Hãy kiểm tra kết nối internet rồi thử lại.",
        ),
        local_server_offline: (
            "Ollama chưa chạy",
            "Hãy mở Ollama, hoặc kiểm tra địa chỉ của nó trong Cài đặt.",
        ),
        timeout: ("{provider} phản hồi quá lâu", "Hãy thử lại sau giây lát."),
        provider_outage: (
            "{provider} đang gặp sự cố",
            "Dịch vụ đang ngừng hoạt động hoặc quá tải. Hãy thử lại sau.",
        ),
        bad_response: (
            "{target} trả về câu trả lời không dùng được",
            "Hãy thử lại hoặc chọn mô hình khác.",
        ),
        access_denied: (
            "{provider} từ chối truy cập",
            "Tài khoản hoặc key của bạn không được phép dùng tính năng này. Hãy kiểm tra gói hoặc quyền truy cập mô hình.",
        ),
        microphone_unavailable: (
            "Không dùng được micro",
            "Hãy cắm micro, đóng các ứng dụng đang dùng micro và cho phép truy cập micro trong cài đặt quyền riêng tư của Windows.",
        ),
        audio_output_unavailable: (
            "Không có thiết bị phát âm thanh",
            "Hãy cắm loa hoặc tai nghe, hoặc chọn thiết bị phát trong cài đặt âm thanh của Windows.",
        ),
        disk_full: (
            "Không đủ dung lượng ổ đĩa",
            "Hãy giải phóng dung lượng rồi thử lại.",
        ),
        file_access_denied: (
            "Tệp đang được dùng hoặc bị bảo vệ",
            "Hãy đóng chương trình đang dùng tệp, hoặc chọn thư mục khác.",
        ),
        download_damaged: (
            "Bản tải xuống bị hỏng hoặc chưa hoàn tất",
            "Hãy kiểm tra kết nối internet rồi thử lại.",
        ),
        other_title: "{feature} thất bại",
        other_hint: "Hãy thử lại. Nếu lỗi vẫn lặp lại, nhật ký ứng dụng có chi tiết.",
        unnamed_feature: "Yêu cầu",
        feature_text_to_speech: "Đọc chữ (TTS)",
        wait_moment: "sau giây lát",
        wait_seconds: "sau khoảng {n} giây",
        wait_minutes: "sau khoảng {n} phút",
        wait_hours: "sau khoảng {n} giờ",
    }
}

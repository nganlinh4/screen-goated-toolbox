use crate::gui::locale::WorkspaceLocaleText;

pub(super) fn get() -> WorkspaceLocaleText {
    WorkspaceLocaleText {
        history_btn: "Lịch sử",
        history_title: "Thư viện kết quả",
        max_items_label: "Giới hạn lưu:",
        history_empty: "Chưa có lịch sử nào.",
        history_write_failed: "Không thể lưu lịch sử. Các kết quả trước vẫn được giữ lại. Hãy thử lại thao tác.",
        history_load_failed: "Không thể tải lịch sử. Dữ liệu hiện có vẫn được giữ lại. Kiểm tra bộ nhớ rồi khởi động lại ứng dụng.",
        clear_all_history_btn: "Dọn tất cả",
        view_image_btn: "Xem ảnh",
        listen_audio_btn: "Nghe audio",
        view_text_btn: "Xem text",
        tips_title: "Mẹo sử dụng",
        tips_btn: "Mẹo",
        tips_intro: "Cử chỉ ẩn, cách khôi phục và hành vi chạy nền.",
        tips_sections: super::super::tips::vi(),
        tips_click_hint: "Xem các hành vi ẩn",
        restore_preset_btn: "Khôi phục",
        restore_preset_tooltip: "Đặt lại cài đặt preset và giữ nguyên phím tắt",
        search_doing: "Đang thực thi",
        search_searching: "tìm kiếm",
        search_query_label: "Truy vấn tìm kiếm:",
        search_found_sources: "ĐÃ TÌM THẤY {} NGUỒN",
        search_sources_label: "Nguồn tham khảo (theo độ liên quan):",
        search_no_title: "(Không có tiêu đề)",
        search_synthesizing: "ĐANG TỔNG HỢP THÔNG TIN...",
        search_analyzed_sources: "Đã phân tích {} nguồn",
        search_processing: "Đang xử lý và tóm tắt kết quả...",
        history_show_more: "Xem thêm",
        history_show_less: "Thu gọn",
    }
}

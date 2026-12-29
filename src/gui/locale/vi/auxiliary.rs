use crate::gui::locale::AuxiliaryLocaleText;

pub(super) const fn get() -> AuxiliaryLocaleText {
    AuxiliaryLocaleText {
        download: super::download::get(),
        managed_tools: super::managed_tools::get(),
        continuous_mode_activated: "Hoạt động liên tục, bấm {hotkey} để thoát",
        continuous_mode_title_suffix: "Chế độ liên tục",
        continuous_mode_right_mouse_hint: ", DÙNG CHUỘT PHẢI.",
        win_select_title: "Chọn Cửa Sổ để Quay",
        win_select_subtitle: "Nhấn Escape hoặc click bên ngoài để hủy",
        win_select_count: "{} cửa sổ",
        win_select_display_only_badge: "CHỈ MÀN HÌNH",
        win_select_display_only_title: "Hãy dùng Quay màn hình",
        win_select_display_only_message: "Không thể quay ổn định cửa sổ toàn màn hình hoặc trình chiếu này như một cửa sổ riêng. Hãy chọn Quay màn hình.",
        win_select_display_only_action: "Quay lại danh sách cửa sổ",
    }
}

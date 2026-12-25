use crate::gui::locale::WorkspaceLocaleText;

pub(super) fn get() -> WorkspaceLocaleText {
    WorkspaceLocaleText {
        history_btn: "History",
        history_title: "Result Library",
        max_items_label: "Max Items:",
        history_empty: "No history yet.",
        history_write_failed: "History could not be saved. Previous results were kept. Try the action again.",
        history_load_failed: "History could not be loaded. Existing data was kept. Check storage and restart the app.",
        clear_all_history_btn: "Clear All",
        view_image_btn: "View Image",
        listen_audio_btn: "Listen Audio",
        view_text_btn: "View Text",
        tips_title: "Usage Tips",
        tips_btn: "Tips",
        tips_intro: "Hidden gestures, recovery paths, and background behaviors.",
        tips_sections: super::super::tips::en(),
        tips_click_hint: "Browse hidden behaviors",
        restore_preset_btn: "Restore",
        restore_preset_tooltip: "Reset preset settings while keeping its hotkeys",
        search_doing: "Running",
        search_searching: "searching",
        search_query_label: "Search queries:",
        search_found_sources: "FOUND {} SOURCES",
        search_sources_label: "Reference sources (by relevance):",
        search_no_title: "(No title)",
        search_synthesizing: "SYNTHESIZING INFO...",
        search_analyzed_sources: "Analyzed {} sources",
        search_processing: "Processing and summarizing results...",
        history_show_more: "Show more",
        history_show_less: "Show less",
    }
}

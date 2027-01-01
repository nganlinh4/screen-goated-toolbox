package dev.screengoated.toolbox.mobile.service.dj

/** The words around the page. The page brings its own. */
internal data class DjWords(
    val fetchTitle: String,
    val fetchText: String,
    val fetchOnMobileData: String,
    val fetch: String,
    val later: String,
    val noPage: String,
    val again: String,
    val oldWebView: String,
    val tool: String,
    val toolHelp: String,
    val unable: String,
    val stopped: String,
) {
    companion object {
        fun of(language: String): DjWords = when (language) {
            "vi" -> VIETNAMESE
            "ko" -> KOREAN
            else -> ENGLISH
        }

        private val ENGLISH = DjWords(
            fetchTitle = "Get the music engine?",
            fetchText = "It makes the music on this phone, without internet and without limits. " +
                "The download is {} MB, one time only.",
            fetchOnMobileData = "You are on mobile data now.",
            fetch = "Download",
            later = "Not now",
            noPage = "The DJ could not be loaded. Check your internet connection.",
            again = "Try again",
            oldWebView = "Update Android System WebView in the Play Store to use the DJ.",
            tool = "Music engine",
            toolHelp = "Makes the music for Be a DJ on this phone, without internet.",
            unable = "This phone is not fast enough",
            stopped = "The download stopped. It goes on where it was.",
        )
        private val VIETNAMESE = DjWords(
            fetchTitle = "Tải bộ tạo nhạc?",
            fetchText = "Nhạc được tạo ngay trên điện thoại này, không cần mạng và không giới hạn. " +
                "Chỉ cần tải {} MB một lần.",
            fetchOnMobileData = "Bạn đang dùng dữ liệu di động.",
            fetch = "Tải xuống",
            later = "Để sau",
            noPage = "Không mở được DJ. Hãy kiểm tra kết nối mạng.",
            again = "Thử lại",
            oldWebView = "Hãy cập nhật Android System WebView trong Play Store để dùng DJ.",
            tool = "Bộ tạo nhạc",
            toolHelp = "Tạo nhạc cho mục Làm DJ ngay trên điện thoại này, không cần mạng.",
            unable = "Điện thoại này không đủ nhanh",
            stopped = "Tải xuống bị dừng. Lần sau sẽ tải tiếp.",
        )
        private val KOREAN = DjWords(
            fetchTitle = "음악 엔진을 받을까요?",
            fetchText = "이 휴대폰에서 인터넷 없이, 제한 없이 음악을 만듭니다. 한 번만 {} MB를 받으면 됩니다.",
            fetchOnMobileData = "지금 모바일 데이터를 사용 중입니다.",
            fetch = "받기",
            later = "나중에",
            noPage = "DJ를 불러오지 못했습니다. 인터넷 연결을 확인하세요.",
            again = "다시 시도",
            oldWebView = "DJ를 사용하려면 Play 스토어에서 Android System WebView를 업데이트하세요.",
            tool = "음악 엔진",
            toolHelp = "DJ 되기의 음악을 이 휴대폰에서 인터넷 없이 만듭니다.",
            unable = "이 휴대폰은 속도가 부족합니다",
            stopped = "다운로드가 멈췄습니다. 이어서 받을 수 있습니다.",
        )
    }
}

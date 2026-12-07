package dev.screengoated.toolbox.mobile.ui.i18n

internal val koreanUserFailureLocale = UserFailureLocale(
    missingKey = "{provider} API 키가 없습니다" to "설정에서 {provider} API 키를 입력해 주세요.",
    invalidKey = "{provider}이(가) API 키를 거부했습니다" to
        "설정에서 키를 확인해 주세요. 잘못 입력되었거나 만료 또는 폐기되었을 수 있습니다.",
    quotaExhausted = "{provider} 사용 한도에 도달했습니다" to
        "요금제의 요청 한도를 모두 사용했습니다. 잠시 기다리거나 {provider} 요금제와 결제 정보를 확인해 주세요.",
    rateLimited = "{provider}이(가) 요청을 제한하고 있습니다" to "요청이 너무 많습니다. 몇 초 후 다시 시도해 주세요.",
    modelUnavailable = "{target}을(를) 사용할 수 없습니다" to
        "모델이 제거되었거나 이 키로는 사용할 수 없습니다. 다른 모델을 선택해 주세요.",
    localModelMissing = "Ollama에 {target}이(가) 설치되어 있지 않습니다" to
        "Ollama로 모델을 내려받거나 다른 모델을 선택해 주세요.",
    unsupported = "{target}은(는) 이 단계의 요청을 처리할 수 없습니다" to
        "웹 검색 등 이 단계에서 쓰는 기능을 지원하지 않습니다. 이 단계에 다른 모델을 선택해 주세요.",
    providerDisabled = "설정에서 {provider}이(가) 꺼져 있습니다" to
        "설정에서 켜거나 다른 제공업체의 모델을 선택해 주세요.",
    regionUnsupported = "이 지역에서는 {provider}을(를) 사용할 수 없습니다" to "다른 제공업체의 모델을 선택해 주세요.",
    inputTooLarge = "{target}에 비해 입력이 너무 큽니다" to
        "더 짧은 텍스트, 더 작은 이미지 또는 더 짧은 오디오를 사용해 주세요.",
    contentBlocked = "{provider}이(가) 이 요청을 차단했습니다" to "제공업체의 안전 필터가 이 내용을 거부했습니다.",
    offline = "{provider}에 연결할 수 없습니다" to "인터넷 연결을 확인해 주세요.",
    connectionLost = "{provider} 연결이 끊어졌습니다" to
        "연결이 도중에 끊겼습니다. 인터넷 연결을 확인하고 다시 시도해 주세요.",
    localServerOffline = "Ollama가 실행 중이 아닙니다" to "Ollama를 실행하거나 설정에서 주소를 확인해 주세요.",
    timeout = "{provider}의 응답이 너무 늦습니다" to "잠시 후 다시 시도해 주세요.",
    providerOutage = "{provider}에 문제가 발생했습니다" to "서비스가 중단되었거나 과부하 상태입니다. 나중에 다시 시도해 주세요.",
    badResponse = "{target}의 응답을 사용할 수 없습니다" to "다시 시도하거나 다른 모델을 선택해 주세요.",
    accessDenied = "{provider}이(가) 접근을 거부했습니다" to
        "계정이나 키에 이 기능을 사용할 권한이 없습니다. 요금제나 모델 접근 권한을 확인해 주세요.",
    microphoneUnavailable = "마이크를 사용할 수 없습니다" to
        "마이크를 연결하고, 마이크를 사용하는 다른 앱을 닫고, Android 설정에서 마이크 접근을 허용해 주세요.",
    audioOutputUnavailable = "오디오 출력 장치가 없습니다" to
        "스피커나 헤드폰을 연결하거나 Android 소리 설정에서 출력 장치를 확인해 주세요.",
    diskFull = "저장 공간이 부족합니다" to "기기의 저장 공간을 확보한 후 다시 시도해 주세요.",
    fileAccessDenied = "파일이 사용 중이거나 보호되어 있습니다" to "파일을 사용하는 앱을 닫거나 다른 폴더를 선택해 주세요.",
    downloadDamaged = "다운로드가 손상되었거나 완료되지 않았습니다" to "인터넷 연결을 확인하고 다시 시도해 주세요.",
    otherTitle = "{feature} 실패",
    otherHint = "다시 시도해 주세요. 계속 발생하면 앱 로그에서 자세한 내용을 확인할 수 있습니다.",
    unnamedFeature = "요청",
    featureTextToSpeech = "음성 읽기(TTS)",
    rateLimitedUntil = "{target}의 요청 한도가 일시적으로 초과되었습니다" to
        "{wait} 다시 사용할 수 있습니다. 그동안 다른 모델을 선택해 주세요.",
    pausedUntil = "최근 오류로 {target}을(를) 잠시 쉬게 했습니다" to "{wait} 다시 사용할 수 있습니다.",
    waitMoment = "잠시 후",
    waitSeconds = "약 {n}초 후",
    waitMinutes = "약 {n}분 후",
    waitHours = "약 {n}시간 후",
)

internal val vietnameseUserFailureLocale = UserFailureLocale(
    missingKey = "Chưa có API key của {provider}" to "Hãy nhập API key của {provider} trong Cài đặt.",
    invalidKey = "{provider} từ chối API key" to
        "Hãy kiểm tra key trong Cài đặt. Key có thể bị nhập sai, hết hạn hoặc đã bị thu hồi.",
    quotaExhausted = "Đã hết hạn mức {provider}" to
        "Gói của bạn đã dùng hết số yêu cầu cho phép. Hãy chờ một phút, hoặc kiểm tra gói và thanh toán với {provider}.",
    rateLimited = "{provider} đang giới hạn yêu cầu" to "Có quá nhiều yêu cầu cùng lúc. Hãy chờ vài giây rồi thử lại.",
    modelUnavailable = "{target} không khả dụng" to
        "Mô hình này đã bị gỡ, hoặc key của bạn không dùng được. Hãy chọn mô hình khác.",
    localModelMissing = "{target} chưa được cài trong Ollama" to "Hãy tải mô hình bằng Ollama, hoặc chọn mô hình khác.",
    unsupported = "{target} không làm được yêu cầu của bước này" to
        "Mô hình không hỗ trợ tính năng mà bước này dùng, ví dụ tìm kiếm web. Hãy chọn mô hình khác cho bước này.",
    providerDisabled = "{provider} đang bị tắt trong Cài đặt" to
        "Hãy bật lại trong Cài đặt, hoặc chọn mô hình của nhà cung cấp khác.",
    regionUnsupported = "{provider} không hỗ trợ khu vực của bạn" to "Hãy chọn mô hình của nhà cung cấp khác.",
    inputTooLarge = "Dữ liệu quá lớn cho {target}" to "Hãy dùng văn bản ngắn hơn, ảnh nhỏ hơn hoặc âm thanh ngắn hơn.",
    contentBlocked = "{provider} đã chặn yêu cầu này" to "Bộ lọc an toàn của nhà cung cấp đã từ chối nội dung này.",
    offline = "Không kết nối được {provider}" to "Hãy kiểm tra kết nối internet.",
    connectionLost = "Mất kết nối với {provider}" to
        "Kết nối bị ngắt giữa chừng. Hãy kiểm tra kết nối internet rồi thử lại.",
    localServerOffline = "Ollama chưa chạy" to "Hãy mở Ollama, hoặc kiểm tra địa chỉ của nó trong Cài đặt.",
    timeout = "{provider} phản hồi quá lâu" to "Hãy thử lại sau giây lát.",
    providerOutage = "{provider} đang gặp sự cố" to "Dịch vụ đang ngừng hoạt động hoặc quá tải. Hãy thử lại sau.",
    badResponse = "{target} trả về câu trả lời không dùng được" to "Hãy thử lại hoặc chọn mô hình khác.",
    accessDenied = "{provider} từ chối truy cập" to
        "Tài khoản hoặc key của bạn không được phép dùng tính năng này. Hãy kiểm tra gói hoặc quyền truy cập mô hình.",
    microphoneUnavailable = "Không dùng được micro" to
        "Hãy cắm micro, đóng các ứng dụng đang dùng micro và cho phép truy cập micro trong cài đặt Android.",
    audioOutputUnavailable = "Không có thiết bị phát âm thanh" to
        "Hãy cắm loa hoặc tai nghe, hoặc kiểm tra thiết bị phát trong cài đặt âm thanh của Android.",
    diskFull = "Không đủ dung lượng lưu trữ" to "Hãy giải phóng dung lượng trên thiết bị rồi thử lại.",
    fileAccessDenied = "Tệp đang được dùng hoặc bị bảo vệ" to "Hãy đóng ứng dụng đang dùng tệp, hoặc chọn thư mục khác.",
    downloadDamaged = "Bản tải xuống bị hỏng hoặc chưa hoàn tất" to "Hãy kiểm tra kết nối internet rồi thử lại.",
    otherTitle = "{feature} thất bại",
    otherHint = "Hãy thử lại. Nếu lỗi vẫn lặp lại, nhật ký ứng dụng có chi tiết.",
    unnamedFeature = "Yêu cầu",
    featureTextToSpeech = "Đọc chữ (TTS)",
    rateLimitedUntil = "{target} đang bị giới hạn yêu cầu" to "Có thể dùng lại {wait}. Trong lúc đó hãy chọn mô hình khác.",
    pausedUntil = "{target} tạm nghỉ sau các lỗi gần đây" to "Có thể dùng lại {wait}.",
    waitMoment = "sau giây lát",
    waitSeconds = "sau khoảng {n} giây",
    waitMinutes = "sau khoảng {n} phút",
    waitHours = "sau khoảng {n} giờ",
)

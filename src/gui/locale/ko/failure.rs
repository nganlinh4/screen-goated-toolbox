use crate::gui::locale::FailureLocaleText;

pub(super) const fn get() -> FailureLocaleText {
    FailureLocaleText {
        missing_key: (
            "{provider} API 키가 없습니다",
            "설정에서 {provider} API 키를 입력해 주세요.",
        ),
        invalid_key: (
            "{provider}이(가) API 키를 거부했습니다",
            "설정에서 키를 확인해 주세요. 잘못 입력되었거나 만료 또는 폐기되었을 수 있습니다.",
        ),
        quota_exhausted: (
            "{provider} 사용 한도에 도달했습니다",
            "요금제의 요청 한도를 모두 사용했습니다. 잠시 기다리거나 {provider} 요금제와 결제 정보를 확인해 주세요.",
        ),
        rate_limited: (
            "{provider}이(가) 요청을 제한하고 있습니다",
            "요청이 너무 많습니다. 몇 초 후 다시 시도해 주세요.",
        ),
        model_unavailable: (
            "{target}을(를) 사용할 수 없습니다",
            "모델이 제거되었거나 이 키로는 사용할 수 없습니다. 다른 모델을 선택해 주세요.",
        ),
        local_model_missing: (
            "Ollama에 {target}이(가) 설치되어 있지 않습니다",
            "Ollama로 모델을 내려받거나 다른 모델을 선택해 주세요.",
        ),
        unsupported: (
            "{target}은(는) 이 단계의 요청을 처리할 수 없습니다",
            "웹 검색 등 이 단계에서 쓰는 기능을 지원하지 않습니다. 이 단계에 다른 모델을 선택해 주세요.",
        ),
        provider_disabled: (
            "설정에서 {provider}이(가) 꺼져 있습니다",
            "설정에서 켜거나 다른 제공업체의 모델을 선택해 주세요.",
        ),
        rate_limited_until: (
            "{target}의 요청 한도가 일시적으로 초과되었습니다",
            "{wait} 다시 사용할 수 있습니다. 그동안 다른 모델을 선택해 주세요.",
        ),
        paused_until: (
            "최근 오류로 {target}을(를) 잠시 쉬게 했습니다",
            "{wait} 다시 사용할 수 있습니다.",
        ),
        region_unsupported: (
            "이 지역에서는 {provider}을(를) 사용할 수 없습니다",
            "다른 제공업체의 모델을 선택해 주세요.",
        ),
        input_too_large: (
            "{target}에 비해 입력이 너무 큽니다",
            "더 짧은 텍스트, 더 작은 이미지 또는 더 짧은 오디오를 사용해 주세요.",
        ),
        content_blocked: (
            "{provider}이(가) 이 요청을 차단했습니다",
            "제공업체의 안전 필터가 이 내용을 거부했습니다.",
        ),
        offline: (
            "{provider}에 연결할 수 없습니다",
            "인터넷 연결을 확인해 주세요.",
        ),
        connection_lost: (
            "{provider} 연결이 끊어졌습니다",
            "연결이 도중에 끊겼습니다. 인터넷 연결을 확인하고 다시 시도해 주세요.",
        ),
        local_server_offline: (
            "Ollama가 실행 중이 아닙니다",
            "Ollama를 실행하거나 설정에서 주소를 확인해 주세요.",
        ),
        timeout: (
            "{provider}의 응답이 너무 늦습니다",
            "잠시 후 다시 시도해 주세요.",
        ),
        provider_outage: (
            "{provider}에 문제가 발생했습니다",
            "서비스가 중단되었거나 과부하 상태입니다. 나중에 다시 시도해 주세요.",
        ),
        bad_response: (
            "{target}의 응답을 사용할 수 없습니다",
            "다시 시도하거나 다른 모델을 선택해 주세요.",
        ),
        access_denied: (
            "{provider}이(가) 접근을 거부했습니다",
            "계정이나 키에 이 기능을 사용할 권한이 없습니다. 요금제나 모델 접근 권한을 확인해 주세요.",
        ),
        microphone_unavailable: (
            "마이크를 사용할 수 없습니다",
            "마이크를 연결하고, 마이크를 사용하는 다른 앱을 닫고, Windows 개인정보 설정에서 마이크 접근을 허용해 주세요.",
        ),
        audio_output_unavailable: (
            "오디오 출력 장치가 없습니다",
            "스피커나 헤드폰을 연결하거나 Windows 소리 설정에서 출력 장치를 선택해 주세요.",
        ),
        disk_full: (
            "디스크 공간이 부족합니다",
            "드라이브 공간을 확보한 후 다시 시도해 주세요.",
        ),
        file_access_denied: (
            "파일이 사용 중이거나 보호되어 있습니다",
            "파일을 사용하는 프로그램을 닫거나 다른 폴더를 선택해 주세요.",
        ),
        download_damaged: (
            "다운로드가 손상되었거나 완료되지 않았습니다",
            "인터넷 연결을 확인하고 다시 시도해 주세요.",
        ),
        other_title: "{feature} 실패",
        other_hint: "다시 시도해 주세요. 계속 발생하면 앱 로그에서 자세한 내용을 확인할 수 있습니다.",
        unnamed_feature: "요청",
        feature_text_to_speech: "음성 읽기(TTS)",
        wait_moment: "잠시 후",
        wait_seconds: "약 {n}초 후",
        wait_minutes: "약 {n}분 후",
        wait_hours: "약 {n}시간 후",
    }
}

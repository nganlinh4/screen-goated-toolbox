package dev.screengoated.toolbox.mobile.preset

import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MultipartBody
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException

internal fun AudioApiClient.transcribeWithGroq(
    model: PresetModelDescriptor,
    wavBytes: ByteArray,
    apiKey: String,
    inputLanguage: String? = null,
): String {
    if (apiKey.isBlank()) throw IOException("NO_API_KEY:groq")

    val language = if (model.inputLanguageSet == "whisper") whisperLanguageCode(inputLanguage) else null
    val multipartBody = transcriptionMultipart(model.fullName, AudioUpload.fromWav(wavBytes), language)
    val request = Request.Builder()
        .url("https://api.groq.com/openai/v1/audio/transcriptions")
        .header("Authorization", "Bearer $apiKey")
        .post(multipartBody)
        .build()

    val policy = audioRequestDeadlinePolicy(model, wavBytes.size)
    httpClient.newPresetCall(request, model, streamingEnabled = false, policy = policy).execute().use { response ->
        ModelUsageStats.update(model.provider, model.fullName, response.headers)
        if (!response.isSuccessful) {
            val code = response.code
            if (code == 401) throw IOException(invalidApiKeyMessage("groq"))
            throw IOException(response.providerFailureMessage("Groq audio request"))
        }
        val body = response.body.string().orEmpty()
        return org.json.JSONObject(body).optString("text").trim()
    }
}

internal fun transcriptionMultipart(modelName: String, audio: AudioUpload, language: String?): MultipartBody =
    MultipartBody.Builder()
        .setType(MultipartBody.FORM)
        .addFormDataPart("model", modelName)
        .addFormDataPart("file", audio.fileName, audio.bytes.toRequestBody(audio.mediaType.toMediaType()))
        .apply { language?.let { addFormDataPart("language", it) } }
        .build()

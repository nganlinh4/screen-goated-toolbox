/**
 * Failure wording: one headline per failed action, and one cause sentence per
 * failure kind (see `src/lib/failureCause.ts`). Cause sentences mirror the
 * host's `user_failure` wording so the app and recorder say the same thing.
 */
export const enFailure = {
  failureProviderFallback: 'the provider',
  failureCauseMissingKey: 'No API key for {provider}. Add it in Settings.',
  failureCauseInvalidKey: '{provider} rejected the API key. Check it in Settings; it may be mistyped, expired or revoked.',
  failureCauseQuotaExhausted: '{provider} quota is used up. Wait a minute, or check your plan and billing with {provider}.',
  failureCauseRateLimited: '{provider} is limiting requests. Wait a few seconds and try again.',
  failureCauseModelUnavailable: 'The selected model is not available with your key. Choose another model.',
  failureCauseUnsupported: "The selected model can't do what this step asks, such as web search. Choose another model.",
  failureCauseProviderDisabled: '{provider} is turned off in Settings. Turn it on, or choose a model from another provider.',
  failureCauseBadResponse: 'The model sent an unusable answer. Try again, or choose another model.',
  failureCauseRegionUnsupported: '{provider} is not available in your region. Choose a model from another provider.',
  failureCauseInputTooLarge: 'The input is too large for the selected model. Use shorter audio or text.',
  failureCauseContentBlocked: '{provider} blocked this request with its safety filter.',
  failureCauseOffline: "Can't reach {provider}. Check your internet connection.",
  failureCauseTimeout: '{provider} took too long to respond. Try again in a moment.',
  failureCauseProviderOutage: '{provider} is having problems. Try again later.',
  failureCauseAccessDenied: "{provider} refused access. Check your plan or the model's access.",
  failureCauseMicrophoneUnavailable: 'The microphone is unavailable. Connect one, close apps using it, and allow microphone access in Windows privacy settings.',
  failureCauseAudioOutputUnavailable: 'No audio output device. Connect speakers or headphones, or choose one in Windows sound settings.',
  failureCauseDiskFull: 'The drive is full. Free up space or choose another folder, then try again.',
  failureCauseFileAccessDenied: 'The file is in use or protected. Close programs using it, or choose another folder.',
  failureCauseDownloadDamaged: 'The download was damaged or incomplete. Check your internet connection and try again.',
  failureCauseFileMissing: 'A source file is missing. It may have been moved or deleted.',
  failureCauseEncoderUnavailable: 'The video encoder could not run. Update your graphics driver or choose another format.',
  failureCauseGpuUnavailable: 'The graphics device is unavailable or was reset. Update your graphics driver or restart the app.',
  failureCauseUnsupportedMedia: "This file's format or codec is not supported.",
  failureCauseRecorderClosing: 'The recorder is closing. Wait for it to finish, then try again.',
  failureCauseRecordingPending: 'A previous recording still needs to be saved or dismissed first.',
  failureCauseRecordingActive: 'A recording is already running.',
  failureCauseExportRunning: 'An export is still finishing or cleaning up. Wait a moment, or restart the app if it stays stuck.',

  recordingStartFailed: 'Could not start the recording.',
  recordingStopFailed: 'Could not finish the recording.',
  videoImportFailed: 'Could not import the video.',
  audioImportFailed: 'Could not import the audio.',
  audioImportRecorderClosing: 'The recorder is closing; audio import cannot start yet.',
  audioImportProjectChanged: 'The open project changed while audio was importing. Import it again.',
  audioImportInProgress: 'Audio import is in progress; try saving again when it finishes.',
  audioImportEditsUnsaved: 'Audio was saved, but later edits are not saved. Retry saving the current edits.',
  audioImportPreviewFailed: 'Audio was saved, but its preview could not be opened.',
  subtitleImportFailed: 'Could not import the subtitles.',
  subtitleImportEmpty: 'No subtitles were found in this file.',
  subtitleImportProjectChanged: 'The open project changed while subtitles were importing. Import them again.',
  videoPlaybackFailed: 'The video could not be played.',
  backgroundDownloadFailed: 'Could not download the background.',
  subtitleMethodUnavailable: 'This subtitle method is unavailable.',
} as const;

export type TranslationFailureCatalog = {
  [K in keyof typeof enFailure]: string;
};

import { lazy, Suspense } from "react";
import { Header } from "@/components/Header";
import { SequencePillChain } from "@/components/SequencePillChain";
import { DragDropOverlay } from "@/components/DragDropOverlay";
import { RecordingHint } from "@/components/RecordingHint";
import { ResizeBorders } from "@/components/layout/ResizeBorders";
import type { AppViewProps } from "@/components/appViewProps";

const EditorOverlays = lazy(() => import("@/components/EditorOverlays").then(
  (module) => ({ default: module.EditorOverlays }),
));
const RecoveryNotices = lazy(() => import("@/components/RecoveryNotices"));
const EditorMain = lazy(() => import("@/components/EditorMain").then(
  (module) => ({ default: module.EditorMain }),
));

export type { AppViewProps };

export function AppView(props: AppViewProps) {
  const {
    onPopulateS2sSubtitles,
    activeClipId,
    activePanel,
    applyNarrationAudioSegments,
    armProjectInteractionShieldRelease,
    audioDownloadHook,
    audioRef,
    autoSplitMaxUnits,
    autoSplitSubtitles,
    autoZoomConfig,
    backgroundConfig,
    beginBatch,
    beginProjectInteractionShield,
    canUseSelectedSubtitleMethod,
    canvasRef,
    captureFps,
    captureSource,
    closeHotkeyDialog,
    commitBatch,
    composition,
    getNarrationSourceSnapshot,
    currentProjectData,
    currentProjectIdRef,
    currentRawMicAudioPath,
    currentRawVideoPath,
    currentRecordingMode,
    currentTime,
    currentVideo,
    customCanvasBaseDimensions,
    duration,
    editingKeystrokeSegmentId,
    editingKeyframeId,
    editingSubtitleId,
    editingTextId,
    error,
    exportHook,
    finalizeNarrationAudioSegments,
    flushSeek,
    getAutoCanvasSelectionConfig,
    handleActivateCustomCanvas,
    handleAddKeystrokeSegment,
    handleAddPointerSegment,
    handleAddText,
    handleApplyCanvasRatioPreset,
    handleApplyCrop,
    handleAutoZoom,
    handleAutoZoomConfigChange,
    handleBackgroundUpload,
    handleCancelCrop,
    handleCancelSubtitleGeneration,
    handleCloseProject,
    handleClearProjects,
    handleCommitAudioSegments,
    handleCommitNarrationSegments,
    handleDeleteAudioSegments,
    handleDeleteKeyframe,
    handleDeleteNarrationSegments,
    handleDeleteProject,
    handleGenerateSubtitles,
    handleKeystrokeDelayChange,
    handleLoadProjectFromGrid,
    handleOpenInsertProjectPicker,
    handleOpenRawVideoDialog,
    handlePickProjectForSequence,
    handlePreviewMouseDown,
    handleRemoveHotkey,
    handleRemoveRecentUpload,
    handleRenameProject,
    handleRemoveSequenceClip,
    handleSelectMonitorCapture,
    handleSelectSequenceClip,
    handleSelectWindowCapture,
    handleSelectedSubtitleIdsChange,
    handleSelectedTextIdsChange,
    handleSequenceModeChange,
    handleSmartPointerHiding,
    handleToggleCrop,
    handleToggleKeystrokeMode,
    handleTogglePlayPause,
    handleToggleProjects,
    handleToggleRawAutoCopy,
    handleToggleRecordingDeviceAudio,
    handleToggleRecordingMicAudio,
    handleUpdateAudioSegment,
    handleUpdateAudioTrackVolumePoints,
    handleUpdateNarrationSegment,
    handleUpdateNarrationTrackVolumePoints,
    hasAppliedCrop,
    hotkeys,
    importAudio,
    importAudios,
    importSubtitleFile,
    importVideo,
    isBackgroundUploadProcessing,
    isBuffering,
    isCropping,
    isDraggingKeystrokeOverlayRef,
    isGeneratingSubtitles,
    isImporting,
    isImportingAudio,
    isImportingSubtitle,
    isKeystrokeOverlaySelected,
    isLoadingVideo,
    isOverlayMode,
    isPlaceholderBackedProject,
    isPlaying,
    isProjectInteractionShieldVisible,
    isRawActionBusy,
    isRecording,
    isSelectingRecordingAudioApp,
    isResizingKeystrokeOverlayRef,
    isTimelineOnlyProject,
    isVideoReady,
    keystrokeOverlayEditFrame,
    lastRawSavedPath,
    loadingProgress,
    micAudioRef,
    monitors,
    mousePositions,
    nextPreloadAudioRef,
    nextPreloadVideoRef,
    openHotkeyDialog,
    previewAudioResetKey,
    previewContainerRef,
    previewCursorClass,
    previousPreloadAudioRef,
    previousPreloadVideoRef,
    projectPickerMode,
    projects,
    projectsPreviewTargetSnapshotRef,
    rawAutoCopyEnabled,
    rawButtonSavedFlash,
    recentUploads,
    recordingAudioSelection,
    recordingDuration,
    restoreImageRef,
    seek,
    seekIndicatorDir,
    seekIndicatorKey,
    segment,
    selectedRecordingMode,
    setActivePanel,
    setAutoSplitMaxUnits,
    setAutoSplitSubtitles,
    setBackgroundConfig,
    setComposition,
    setCurrentTime,
    setEditingKeystrokeSegmentId,
    setEditingKeyframeId,
    setEditingPointerId,
    setEditingSubtitleId,
    setEditingTextId,
    setIsCanvasResizeDragging,
    setLastRawSavedPath,
    setProjectPickerMode,
    setSegment,
    setSegmentSilently,
    setSelectedRecordingMode,
    setShowRawVideoDialog,
    setSubtitleGeminiPrompt,
    setSubtitleGroqVocabulary,
    setSubtitleLanguageHint,
    setSubtitleMethod,
    setSubtitleSource,
    setTimelineCanvasWidthPx,
    setWebcamConfig,
    setZoomFactor,
    settings,
    showHotkeyDialog,
    showRawVideoDialog,
    spreadFromClipId,
    subtitleGeminiPrompt,
    subtitleGenerationIndicator,
    subtitleGroqVocabulary,
    subtitleLanguageHint,
    subtitleMethod,
    subtitleMethodCapabilities,
    subtitleSource,
    subtitleStatusMessage,
    tempCanvasRef,
    updateZoom,
    thumbnails,
    timelineRef,
    updatePlaceholderProjectDuration,
    videoRef,
    webcamConfig,
    webcamVideoRef,
    zoomFactor,
  } = props;

  const hasEditorOverlay = projects.showProjectsDialog
    || isProjectInteractionShieldVisible
    || isCropping
    || exportHook.isProcessing
    || exportHook.showExportDialog
    || exportHook.showExportSuccessDialog
    || Boolean(exportHook.exportErrorMessage)
    || audioDownloadHook.isProcessing
    || audioDownloadHook.showDialog
    || audioDownloadHook.showResultDialog
    || showRawVideoDialog
    || showHotkeyDialog;

  const importing = isImporting || isImportingAudio || isImportingSubtitle;
  const media = {
    onDropVideo: importVideo, onDropAudio: importAudio,
    onDropAudios: importAudios, onDropSubtitle: importSubtitleFile,
  };
  const setupDisabled = importing || isLoadingVideo || isSelectingRecordingAudioApp ||
    hasEditorOverlay || isOverlayMode;
  return (
    <div className="app-container min-h-screen bg-[var(--surface)]">
      <Suspense fallback={null}><RecoveryNotices ownerClipId={props.loadedClipId} /></Suspense>
      <DragDropOverlay disabled={isRecording || setupDisabled} {...media} />
      <ResizeBorders />
      <Header
        captureTargetId={props.captureTargetId}
        isRecording={isRecording}
        recordingDuration={recordingDuration}
        currentVideo={currentVideo}
        isProcessing={exportHook.isProcessing}
        hotkeys={hotkeys}
        onRemoveHotkey={handleRemoveHotkey}
        onOpenHotkeyDialog={openHotkeyDialog}
        recordingMode={selectedRecordingMode}
        onRecordingModeChange={setSelectedRecordingMode}
        recordingAudioSelection={recordingAudioSelection}
        isSelectingRecordingAudioApp={isSelectingRecordingAudioApp}
        onToggleRecordingDeviceAudio={handleToggleRecordingDeviceAudio}
        onToggleRecordingMicAudio={handleToggleRecordingMicAudio}
        onSelectAllRecordingDeviceAudio={props.handleSelectAllRecordingDeviceAudio}
        onRequestRecordingAudioAppSelection={props.handleRequestRecordingAudioAppSelection}
        rawButtonLabel={rawButtonSavedFlash ? settings.t.rawVideoSavedButton : settings.t.saveRawVideo}
        rawButtonPulse={currentRecordingMode === "withCursor"}
        rawButtonDisabled={!currentRawVideoPath && !lastRawSavedPath}
        onOpenRawVideoDialog={handleOpenRawVideoDialog}
        onExport={exportHook.handleExport}
        onOpenProjects={handleToggleProjects}
        projectsButtonDisabled={isProjectInteractionShieldVisible}
        hideExport={isOverlayMode}
        hideRawVideo={projects.showProjectsDialog}
        captureSource={captureSource}
        captureFps={captureFps}
        monitors={monitors}
        onSelectMonitorCapture={handleSelectMonitorCapture}
        onSelectWindowCapture={handleSelectWindowCapture}
        showProjectsDialog={projects.showProjectsDialog}
        sequenceBreadcrumb={
          !isCropping && composition ? (
            <SequencePillChain
              composition={composition}
              activeClipId={activeClipId}
              spreadFromClipId={spreadFromClipId}
              onSelectClip={(clipId) => { void handleSelectSequenceClip(clipId); }}
              onInsertClip={handleOpenInsertProjectPicker}
              onRemoveClip={(clipId) => { void handleRemoveSequenceClip(clipId); }}
              onModeChange={(mode) => { void handleSequenceModeChange(mode); }}
              onCloseProject={handleCloseProject}
            />
          ) : undefined
        }
      />

      <Suspense fallback={null}><EditorMain
        setup={<RecordingHint media={media} disabled={setupDisabled} shortcut={hotkeys[0]?.name} />}
        getNarrationSourceSnapshot={getNarrationSourceSnapshot}
        renderedProjectEpoch={props.renderedProjectEpoch}
        loadedClipId={props.loadedClipId}
        error={error}
        isOverlayMode={isOverlayMode}
        previewContainerRef={previewContainerRef}
        previewCursorClass={previewCursorClass}
        handlePreviewMouseDown={handlePreviewMouseDown}
        canvasRef={canvasRef}
        tempCanvasRef={tempCanvasRef}
        videoRef={videoRef}
        webcamVideoRef={webcamVideoRef}
        audioRef={audioRef}
        micAudioRef={micAudioRef}
        previousPreloadVideoRef={previousPreloadVideoRef}
        previousPreloadAudioRef={previousPreloadAudioRef}
        nextPreloadVideoRef={nextPreloadVideoRef}
        nextPreloadAudioRef={nextPreloadAudioRef}
        keystrokeOverlayEditFrame={keystrokeOverlayEditFrame}
        isKeystrokeOverlaySelected={isKeystrokeOverlaySelected}
        isDraggingKeystrokeOverlayRef={isDraggingKeystrokeOverlayRef}
        isResizingKeystrokeOverlayRef={isResizingKeystrokeOverlayRef}
        isBuffering={isBuffering}
        isPreviewPlaying={isPlaying}
        currentVideo={currentVideo}
        isTimelineOnly={isTimelineOnlyProject}
        isLoadingVideo={isLoadingVideo}
        loadingProgress={loadingProgress}
        isRecording={isRecording}
        recordingDuration={recordingDuration}
        isCropping={isCropping}
        backgroundConfig={backgroundConfig}
        setBackgroundConfig={setBackgroundConfig}
        beginBatch={beginBatch}
        commitBatch={commitBatch}
        setIsCanvasResizeDragging={setIsCanvasResizeDragging}
        seekIndicatorDir={seekIndicatorDir}
        seekIndicatorKey={seekIndicatorKey}
        audioResetKey={previewAudioResetKey}
        isPlaying={isPlaying}
        isProcessing={exportHook.isProcessing}
        isVideoReady={isVideoReady}
        hasAppliedCrop={hasAppliedCrop}
        currentTime={currentTime}
        duration={duration}
        handleTogglePlayPause={handleTogglePlayPause}
        handleToggleCrop={handleToggleCrop}
        onSetProjectDuration={
          isPlaceholderBackedProject
            ? (nextDuration) =>
                void updatePlaceholderProjectDuration(
                  nextDuration,
                  "edit-project-duration",
                )
            : undefined
        }
        customCanvasBaseDimensions={customCanvasBaseDimensions}
        getAutoCanvasSelectionConfig={getAutoCanvasSelectionConfig}
        handleActivateCustomCanvas={handleActivateCustomCanvas}
        handleApplyCanvasRatioPreset={handleApplyCanvasRatioPreset}
        isAutoCanvasDisabled={
          !!(composition && composition.clips.length > 1 && activeClipId &&
            composition.globalCanvasConfig?.canvasMode === 'auto' &&
            composition.globalCanvasConfig?.autoSourceClipId !== activeClipId)
        }
        segment={segment}
        setSegment={setSegment}
        setSegmentSilently={setSegmentSilently}
        onPopulateS2sSubtitles={onPopulateS2sSubtitles}
        composition={composition}
        setComposition={setComposition}
        handleToggleKeystrokeMode={handleToggleKeystrokeMode}
        handleKeystrokeDelayChange={handleKeystrokeDelayChange}
        mousePositionsLength={mousePositions.length}
        handleAutoZoom={handleAutoZoom}
        autoZoomConfig={autoZoomConfig}
        handleAutoZoomConfigChange={handleAutoZoomConfigChange}
        handleSmartPointerHiding={handleSmartPointerHiding}
        activePanel={activePanel}
        setActivePanel={setActivePanel}
        editingKeyframeId={editingKeyframeId}
        zoomFactor={zoomFactor}
        setZoomFactor={setZoomFactor}
        handleDeleteKeyframe={handleDeleteKeyframe}
        updateZoom={updateZoom}
        webcamConfig={webcamConfig}
        setWebcamConfig={setWebcamConfig}
        recentUploads={recentUploads}
        handleRemoveRecentUpload={handleRemoveRecentUpload}
        handleBackgroundUpload={handleBackgroundUpload}
        isBackgroundUploadProcessing={isBackgroundUploadProcessing}
        editingTextId={editingTextId}
        editingSubtitleId={editingSubtitleId}
        subtitleSource={subtitleSource}
        onSubtitleSourceChange={setSubtitleSource}
        subtitleMethod={subtitleMethod}
        onSubtitleMethodChange={setSubtitleMethod}
        subtitleMethodCapabilities={subtitleMethodCapabilities}
        canUseSelectedSubtitleMethod={canUseSelectedSubtitleMethod}
        selectedSubtitleMethodReason={props.selectedSubtitleMethodReason}
        subtitleLanguageHint={subtitleLanguageHint}
        onSubtitleLanguageHintChange={setSubtitleLanguageHint}
        subtitleGeminiPrompt={subtitleGeminiPrompt}
        onSubtitleGeminiPromptChange={setSubtitleGeminiPrompt}
        subtitleGroqVocabulary={subtitleGroqVocabulary}
        onSubtitleGroqVocabularyChange={setSubtitleGroqVocabulary}
        autoSplitSubtitles={autoSplitSubtitles}
        onAutoSplitSubtitlesChange={setAutoSplitSubtitles}
        autoSplitSubtitleMaxUnits={autoSplitMaxUnits}
        onAutoSplitSubtitleMaxUnitsChange={setAutoSplitMaxUnits}
        isGeneratingSubtitles={isGeneratingSubtitles}
        subtitleStatusMessage={subtitleStatusMessage}
        subtitleGenerationIndicator={subtitleGenerationIndicator}
        handleGenerateSubtitles={handleGenerateSubtitles}
        handleCancelSubtitleGeneration={handleCancelSubtitleGeneration}
        onApplyNarrationSegments={applyNarrationAudioSegments}
        onFinalizeNarrationSegments={finalizeNarrationAudioSegments}
        onSelectedTextIdsChange={handleSelectedTextIdsChange}
        onSelectedSubtitleIdsChange={handleSelectedSubtitleIdsChange}
        projectResetKey={currentProjectData?.id ?? null}
        currentProjectIdRef={currentProjectIdRef}
        currentRawVideoPath={currentRawVideoPath}
        currentRawMicAudioPath={currentRawMicAudioPath}
        currentProjectName={currentProjectData?.name ?? null}
        thumbnails={thumbnails}
        timelineRef={timelineRef}
        editingKeystrokeSegmentId={editingKeystrokeSegmentId}
        setCurrentTime={setCurrentTime}
        setEditingKeyframeId={setEditingKeyframeId}
        setEditingTextId={setEditingTextId}
        setEditingSubtitleId={setEditingSubtitleId}
        setEditingKeystrokeSegmentId={setEditingKeystrokeSegmentId}
        setEditingPointerId={setEditingPointerId}
        seek={seek}
        flushSeek={flushSeek}
        handleAddText={handleAddText}
        handleAddKeystrokeSegment={handleAddKeystrokeSegment}
        handleAddPointerSegment={handleAddPointerSegment}
        setTimelineCanvasWidthPx={setTimelineCanvasWidthPx}
        onPickImportedAudioFile={importAudio}
        onUpdateAudioSegment={handleUpdateAudioSegment}
        onDeleteAudioSegments={handleDeleteAudioSegments}
        onCommitAudioSegments={handleCommitAudioSegments}
        audioTrackVolumePoints={composition?.audioTrackVolumePoints}
        onUpdateAudioTrackVolumePoints={handleUpdateAudioTrackVolumePoints}
        narrationSegments={composition?.narrationSegments}
        onUpdateNarrationSegment={handleUpdateNarrationSegment}
        onDeleteNarrationSegments={handleDeleteNarrationSegments}
        onCommitNarrationSegments={handleCommitNarrationSegments}
        narrationTrackVolumePoints={composition?.narrationTrackVolumePoints}
        onUpdateNarrationTrackVolumePoints={handleUpdateNarrationTrackVolumePoints}
        onAudioTrackDownload={audioDownloadHook.openAudioDownloadDialog}
      /></Suspense>

      {hasEditorOverlay && <Suspense fallback={null}><EditorOverlays
        showProjectsDialog={projects.showProjectsDialog}
        projects={projects.projects}
        onBeginProjectOpen={beginProjectInteractionShield}
        onLoadProject={handleLoadProjectFromGrid}
        onProjectsChange={projects.loadProjects}
        onClearProjects={handleClearProjects}
        onDeleteProject={handleDeleteProject}
        onRenameProject={handleRenameProject}
        currentProjectId={projects.currentProjectId}
        restoreImageRef={restoreImageRef}
        previewTargetSnapshotRef={projectsPreviewTargetSnapshotRef}
        projectPickerMode={projectPickerMode}
        setProjectPickerMode={setProjectPickerMode}
        setShowProjectsDialog={projects.setShowProjectsDialog}
        armProjectInteractionShieldRelease={armProjectInteractionShieldRelease}
        onPickProject={handlePickProjectForSequence}
        onImportVideo={importVideo}
        onImportAudio={importAudio}
        isProjectInteractionShieldVisible={isProjectInteractionShieldVisible}
        isCropping={isCropping}
        currentVideo={currentVideo}
        segment={segment}
        currentTime={currentTime}
        onCancelCrop={handleCancelCrop}
        onApplyCrop={handleApplyCrop}
        exportHook={exportHook}
        audioDownloadHook={audioDownloadHook}
        videoRef={videoRef}
        isVideoReady={isVideoReady}
        showRawVideoDialog={showRawVideoDialog}
        onCloseRawVideoDialog={() => setShowRawVideoDialog(false)}
        lastRawSavedPath={lastRawSavedPath}
        rawAutoCopyEnabled={rawAutoCopyEnabled}
        isRawActionBusy={isRawActionBusy}
        onChangeRawSavedPath={setLastRawSavedPath}
        onToggleRawAutoCopy={handleToggleRawAutoCopy}
        onExportSuccessPathChange={async (newPath) => exportHook.setLastExportedPath(newPath)}
        showHotkeyDialog={showHotkeyDialog}
        onCloseHotkeyDialog={closeHotkeyDialog}
      /></Suspense>}
    </div>
  );
}

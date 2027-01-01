use super::contract::{
    DetectedTextRegion, RecognitionEvidence, TranslationDocument, TranslationRegion,
};
use super::failure::Stage;
use crate::overlay::selection::CapturedRegion;
use anyhow::{Context, Result, bail};
use sgt_screen_text_detector_protocol::{
    recognition::Reading,
    stream::{Event, Region},
};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;
use windows::Win32::Foundation::RECT;

mod coordinator;
mod workers;

enum Message {
    Ocr(Event),
    OcrDone(Result<()>),
    Translated(usize, TranslationRegion),
    BatchDone(usize, Result<super::inference::TranslationOutcome>),
}

struct Batch {
    sequence: usize,
    candidates: Vec<DetectedTextRegion>,
    scene: Vec<DetectedTextRegion>,
    prior_translations: Vec<TranslationRegion>,
}

pub(super) fn translate_region(
    job_id: u64,
    cancel: Arc<AtomicBool>,
    region: CapturedRegion,
) -> Result<()> {
    let trace_id = format!("screen-translate-{job_id}");
    crate::overlay::result::latency::begin(&trace_id);
    let config = crate::APP
        .lock()
        .map_err(|_| anyhow::anyhow!("configuration unavailable"))?
        .config
        .clone();
    let settings = config.screen_translate.clone();
    let model = settings.translation_model.clone();
    let mut processing = super::processing::Progress::show(
        RECT {
            left: region.left,
            top: region.top,
            right: region.left.saturating_add(i32::try_from(region.width)?),
            bottom: region.top.saturating_add(i32::try_from(region.height)?),
        },
        settings.show_glow_box,
    )?;
    let payload = super::image_payload::prepare_png(&region.image, &cancel)?;
    crate::overlay::result::latency::mark(&trace_id, "capture_encoded");
    let width = region.width;
    let height = region.height;
    let mut evidence = Some(super::diagnostics::RunEvidence::begin(
        &trace_id,
        &region,
        &payload.bytes,
        &settings.target_language,
        &model,
        &settings.translation_prompt,
    ));
    let notices = crate::gui::locale::LocaleText::get(&config.ui_language).screen_translate;
    crate::overlay::result::latency::mark(&trace_id, "ocr_dispatched");
    std::thread::scope(|scope| -> Result<()> {
        let work_cancel = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::sync_channel(32);
        let ocr_sender = sender.clone();
        let ocr_cancel = Arc::clone(&work_cancel);
        scope.spawn(move || {
            let send = |mut event| {
                payload.map_event(&mut event);
                ocr_sender
                    .send(Message::Ocr(event))
                    .map_err(|_| anyhow::anyhow!("capture consumer closed"))
            };
            let result = super::detector::incremental::detect(
                &payload.bytes,
                payload.width,
                payload.height,
                &ocr_cancel,
                send,
            );
            let _ = ocr_sender.send(Message::OcrDone(result));
        });
        let requests = workers::start(scope, &sender, &work_cancel, &trace_id, &settings);
        drop(sender);
        let mut capture = Some(region);
        let mut untranslated = Vec::new();
        let mut dispatched = 0;
        let mut causes = Vec::new();
        let mut overlay: Option<super::render::TranslationOverlay> = None;
        let mut candidates = Vec::new();
        let mut indices = HashMap::new();
        let mut groups = None;
        let mut plan: Option<super::units::Plan> = None;
        let mut ocr_done = false;
        let mut accepted_context = Vec::new();
        let mut unresolved = 0;
        let mut first_reading = true;
        let mut first_translation = true;
        let mut batch_sequence = 0;
        let mut queued = None;
        let mut drained = 0;
        let mut document = TranslationDocument {
            regions: Vec::new(),
        };
        let result = (|| -> Result<()> {
            loop {
                if cancel.load(Ordering::Acquire) || !super::runtime::is_current(job_id) {
                    bail!("screen translation cancelled");
                }
                if let Some(overlay) = overlay.as_mut() {
                    overlay.check_ready().context(Stage::Display)?;
                }
                match queued
                    .take()
                    .map(Ok)
                    .unwrap_or_else(|| receiver.recv_timeout(Duration::from_millis(20)))
                {
                    Ok(Message::Ocr(Event::Geometry {
                        regions, layout, ..
                    })) => {
                        crate::overlay::result::latency::mark(&trace_id, "geometry_received");
                        let capture = capture.take().context("duplicate capture geometry")?;
                        candidates = regions
                            .iter()
                            .map(|r| candidate(r, width, height))
                            .collect::<Result<Vec<_>>>()?;
                        processing.geometry(&candidates);
                        indices = candidates
                            .iter()
                            .enumerate()
                            .map(|(i, c)| (u32::from(c.id), i))
                            .collect();
                        let units =
                            super::units::Plan::new(&capture.image, &mut candidates, &layout)?;
                        processing.partition(&units.units);
                        evidence.as_ref().unwrap().units(&units.units, &layout);
                        groups = Some(coordinator::Coordinator::new(&units.candidates, &model));
                        let render_units = Arc::from(units.units.clone());
                        crate::log_info!(
                            "[Screen Translate] trace={trace_id} source_regions={} translation_units={} layout_regions={}",
                            candidates.len(),
                            units.units.len(),
                            layout.len()
                        );
                        plan = Some(units);
                        if !candidates.is_empty() {
                            let renderer = super::render::start(
                                job_id,
                                capture,
                                Arc::from(candidates.clone()),
                                &trace_id,
                                Some(render_units),
                                processing.id(),
                            )
                            .context(Stage::Display)?;
                            overlay = Some(renderer);
                        }
                        crate::overlay::result::latency::mark(&trace_id, "geometry_ready");
                    }
                    Ok(Message::Ocr(Event::Reading { completion })) => {
                        if first_reading {
                            first_reading = false;
                            crate::overlay::result::latency::mark(&trace_id, "ocr_first_output");
                        }
                        let &index = indices
                            .get(&completion.region_id)
                            .context("unknown OCR region")?;
                        match completion.reading {
                            Reading::Text(text) => {
                                candidates[index].source_alternatives = vec![text.clone()];
                                candidates[index].source_text = text;
                            }
                            Reading::Unresolved(_) => unresolved += 1,
                        }
                        let groups = groups.as_mut().context("OCR preceded geometry")?;
                        let plan = plan.as_mut().context("OCR preceded unit partition")?;
                        if let Some(id) = plan.complete(index, &candidates) {
                            groups.completed(id, std::time::Instant::now());
                            if plan.candidates.iter().any(|c| c.id == id && !c.has_words()) {
                                processing.resolved(&[id]);
                            }
                        }
                    }
                    Ok(Message::Ocr(Event::Finished { .. })) => {}
                    Ok(Message::Ocr(_)) => bail!("unexpected capture event"),
                    Ok(Message::OcrDone(result)) => {
                        result?;
                        ocr_done = true;
                        crate::overlay::result::latency::mark(&trace_id, "detector_complete");
                        evidence.as_mut().unwrap().detected(&candidates);
                    }
                    Ok(Message::Translated(lane, region)) => {
                        groups
                            .as_mut()
                            .context("translation preceded scene")?
                            .first_output(
                                lane,
                                region.source_text.len(),
                                std::time::Instant::now(),
                            );
                        accepted_context.push(region.clone());
                        if first_translation {
                            first_translation = false;
                            crate::overlay::result::latency::mark(
                                &trace_id,
                                "provider_first_output",
                            );
                        }
                        if let Some(overlay) = overlay.as_mut() {
                            processing.resolved(&region.member_ids);
                            overlay.send(region)?;
                        }
                    }
                    Ok(Message::BatchDone(lane, result)) => {
                        groups
                            .as_mut()
                            .context("translation preceded scene")?
                            .finished(lane, std::time::Instant::now());
                        let translated = result?;
                        processing.resolved(&translated.unresolved);
                        untranslated.extend(translated.unresolved);
                        causes.extend(translated.cause);
                        document.regions.extend(translated.document.regions);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        bail!("capture pipeline disconnected")
                    }
                }
                // Consume already-arrived completions before choosing a batch.
                // Cache hits can arrive as a burst; splitting that burst adds an
                // avoidable provider round trip. This never waits for new OCR.
                if drained < super::contract::MAX_CANDIDATES
                    && let Ok(message) = receiver.try_recv()
                {
                    queued = Some(message);
                    drained += 1;
                    continue;
                }
                drained = 0;
                if let Some(groups) = groups.as_mut() {
                    let unit_candidates =
                        &plan.as_ref().context("unit partition missing")?.candidates;
                    if let Some(dispatch) =
                        groups.take_ready(unit_candidates, std::time::Instant::now())
                    {
                        if let Some(overlay) = overlay.as_mut() {
                            overlay.wait_ready(&cancel).context(Stage::Display)?;
                        }
                        batch_sequence += 1;
                        dispatched += dispatch.candidates.len();
                        crate::overlay::result::latency::mark(&trace_id, "translation_dispatched");
                        requests[dispatch.lane]
                            .send(Batch {
                                sequence: batch_sequence,
                                candidates: dispatch.candidates,
                                scene: unit_candidates.clone(),
                                prior_translations: accepted_context.clone(),
                            })
                            .context("translation worker stopped")?;
                    }
                }
                if ocr_done && groups.as_ref().is_some_and(coordinator::Coordinator::done) {
                    break;
                }
            }
            if let Some(groups) = &groups {
                groups.remember(&model);
            }
            crate::overlay::result::latency::mark(&trace_id, "translation_complete");
            super::order::by_rank(&mut document.regions, |region| {
                // Empty groups precede every source id, including zero.
                region
                    .member_ids
                    .iter()
                    .copied()
                    .min()
                    .map_or(0, |id| u64::from(id) + 1)
            });
            let recorded = document.clone();
            let translated = !document.regions.is_empty();
            let rendered = if let Some(overlay) = overlay.take() {
                overlay.complete(document).context(Stage::Display)?
            } else {
                0
            };
            let mut warnings = Vec::new();
            if unresolved > 0 {
                warnings.push(format!(
                "{unresolved} detected region(s) could not be read; their units' original pixels were preserved"
            ));
            }
            if !untranslated.is_empty() {
                warnings.push(format!(
                "{} text unit(s) could not be translated; original pixels were preserved (units {:?})", untranslated.len(), untranslated
            ));
            }
            let warning = (!warnings.is_empty()).then(|| warnings.join("; "));
            if let Some(warning) = &warning {
                crate::log_info!("[Screen Translate] {warning}");
            }
            if !untranslated.is_empty() {
                let cause = crate::overlay::process::chain::most_actionable(causes.iter());
                super::failure::show(&super::failure::partial_notice(
                    untranslated.len(),
                    dispatched.max(untranslated.len()),
                    cause,
                    &config.ui_language,
                ));
            }
            if candidates.is_empty() {
                evidence.take().unwrap().no_text();
            } else {
                evidence
                    .take()
                    .unwrap()
                    .finish_with_warning(recorded, rendered, warning);
            }
            // A screen that stays as it was needs a word, or it looks like a failure.
            let notice = if candidates.is_empty() {
                Some(notices.screen_translate_no_text)
            } else {
                (translated && rendered == 0 && untranslated.is_empty())
                    .then_some(notices.screen_translate_unchanged)
            };
            if let Some(notice) = notice {
                crate::overlay::auto_copy_badge::show_notification(notice);
            }
            crate::log_info!("[Screen Translate] ready regions={rendered}");
            Ok(())
        })();
        // Disconnect bounded queues before joining their producers on any exit.
        drop(requests);
        drop(receiver);
        if result.is_err() {
            work_cancel.store(true, Ordering::Release);
        } else {
            processing.finish();
        }
        if let Err(error) = &result
            && let Some(evidence) = evidence.take()
        {
            let mut evidence = evidence;
            evidence.detected(&candidates);
            evidence.fail("incremental_pipeline", error);
        }
        result
    })
}

pub(super) fn candidate(region: &Region, width: u32, height: u32) -> Result<DetectedTextRegion> {
    Ok(DetectedTextRegion {
        id: region.id.try_into()?,
        bounds: super::source_bounds::SourceBounds::from_quad(&region.quad, width, height)?,
        source_text: String::new(),
        source_alternatives: Vec::new(),
        recognition: RecognitionEvidence {
            locator_confidence: region.confidence,
            ..Default::default()
        },
        appearance: None,
    })
}

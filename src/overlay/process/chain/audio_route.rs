use super::attempt_log::StepFailure;
use super::model_walk::{Fallback, ModelWalk, WalkModel};
use crate::api::audio::NoSpeech;
use crate::config::{Config, ProcessingBlock};
use crate::overlay::result::RefineContext;
use crate::retry_model_chain::{AudioRetryOrder, RetryOrder};

pub(super) fn preprocessed_text(
    block_idx: usize,
    result: &Option<(usize, String)>,
) -> Option<&str> {
    result
        .as_ref()
        .and_then(|(index, text)| (*index == block_idx).then_some(text.as_str()))
}

pub(crate) fn streaming_audio_result(
    blocks: &[ProcessingBlock],
    connections: &[(usize, usize)],
    graph_explicit: bool,
    streaming: bool,
    text: String,
) -> Option<(usize, String)> {
    if !streaming {
        return None;
    }
    initial_audio_blocks(blocks, connections, graph_explicit)
        .first()
        .map(|&index| (index, text))
}

/// Sends the recording to the block's model, then along the models that do the
/// same job, so that one failing provider does not cost the user a recording.
pub(super) fn walk_audio_models(
    block: &ProcessingBlock,
    context: &RefineContext,
    chosen: WalkModel,
    config: &Config,
    on_fallback: impl FnMut(Fallback<'_>),
    mut send: impl FnMut(&ProcessingBlock, &WalkModel, &[u8]) -> anyhow::Result<String>,
    is_cancelled: impl Fn() -> bool,
) -> Result<String, StepFailure> {
    let wav = match context {
        RefineContext::Audio(wav) if !wav.is_empty() => wav,
        _ => {
            let error = anyhow::anyhow!("Missing audio context");
            let label = chosen.label(config);
            return Err(StepFailure::new(error, &chosen.provider, &label));
        }
    };
    let chosen_id = chosen.id.clone();
    let order = AudioRetryOrder::for_model(&chosen_id);
    let walk = ModelWalk {
        first: chosen,
        chosen_id: &chosen_id,
        order: order.as_ref().map(|order| order as &dyn RetryOrder),
        search_enabled: false,
        config,
    };
    let (_, result) = walk.run(
        |error| is_cancelled() || error.is::<NoSpeech>(),
        on_fallback,
        |model| {
            let block = ProcessingBlock {
                model: model.id.clone(),
                ..block.clone()
            };
            send(&block, model, wav)
        },
    );
    result
}

/// Audio that can consume the original recording before any processing step.
pub(crate) fn initial_audio_blocks(
    blocks: &[ProcessingBlock],
    connections: &[(usize, usize)],
    graph_explicit: bool,
) -> Vec<usize> {
    let mut found = Vec::new();
    let mut visited = vec![false; blocks.len()];
    let mut pending = vec![0];
    while let Some(index) = pending.pop() {
        let Some(block) = blocks.get(index) else {
            continue;
        };
        if std::mem::replace(&mut visited[index], true) {
            continue;
        }
        if block.block_type == "audio" {
            found.push(index);
        } else if block.block_type == "input_adapter" {
            if connections.is_empty() && !graph_explicit {
                pending.push(index + 1);
            } else {
                pending.extend(
                    connections
                        .iter()
                        .rev()
                        .filter_map(|&(from, to)| (from == index).then_some(to)),
                );
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(kind: &str) -> ProcessingBlock {
        ProcessingBlock {
            block_type: kind.into(),
            ..Default::default()
        }
    }

    fn walk(
        block: &ProcessingBlock,
        context: &RefineContext,
        mut send: impl FnMut(&ProcessingBlock, &[u8]) -> anyhow::Result<String>,
    ) -> Result<String, StepFailure> {
        let config = Config {
            api_key: "test-groq".into(),
            gemini_api_key: "test-gemini".into(),
            use_groq: true,
            use_gemini: true,
            ..Default::default()
        };
        let model = crate::model_config::get_model_by_id(&block.model);
        let chosen = WalkModel {
            id: block.model.clone(),
            full_name: block.model.clone(),
            provider: model.map(|model| model.provider).unwrap_or_default(),
        };
        walk_audio_models(
            block,
            context,
            chosen,
            &config,
            |_| {},
            |block, _, wav| send(block, wav),
            || false,
        )
    }

    // One test, because the walk leaves process-wide cooldowns behind.
    #[test]
    fn a_failed_recording_moves_on_and_a_silent_one_does_not() {
        let audio = RefineContext::Audio(vec![1, 2, 3].into());
        let mut whisper = block("audio");
        whisper.model = "groq-whisper-large-v3-turbo-audio".into();
        whisper.prompt = "kept prompt".into();
        let mut asked = Vec::new();
        let answer = walk(&whisper, &audio, |block, wav| {
            assert_eq!(
                (block.prompt.as_str(), wav),
                ("kept prompt", &[1, 2, 3][..])
            );
            asked.push(block.model.clone());
            match asked.len() {
                1 => Err(anyhow::anyhow!("timeout: receive body")),
                2 => Err(anyhow::anyhow!("Groq API HTTP 503: busy")),
                _ => Ok("words".into()),
            }
        });
        assert_eq!(answer.unwrap(), "words");
        assert_eq!(
            asked,
            [
                "groq-whisper-large-v3-turbo-audio",
                "groq-whisper-large-v3-audio",
                "google-gemini-3-5-transcribe-audio"
            ]
        );

        let mut silent = block("audio");
        silent.model = "google-gemini-3-5-transcribe-audio".into();
        let mut calls = 0;
        for _ in 0..2 {
            let failure = walk(&silent, &audio, |_, _| {
                calls += 1;
                Err(NoSpeech.into())
            })
            .unwrap_err();
            assert!(failure.error.is::<NoSpeech>());
        }
        // Silence neither asks another model nor benches this one.
        assert_eq!(calls, 2);
    }

    #[test]
    fn routes_only_reachable_audio_before_processing_in_branch_order() {
        let blocks = [
            block("input_adapter"),
            block("audio"),
            block("input_adapter"),
            block("audio"),
            block("audio"),
            block("text"),
        ];
        assert_eq!(
            initial_audio_blocks(&blocks, &[(0, 2), (2, 3), (0, 4), (4, 1), (0, 5)], true),
            [3, 4]
        );
    }

    #[test]
    fn linear_adapter_and_direct_audio_and_empty_input() {
        assert_eq!(
            initial_audio_blocks(
                &[block("input_adapter"), block("audio"), block("audio")],
                &[],
                false
            ),
            [1]
        );
        assert_eq!(initial_audio_blocks(&[block("audio")], &[], false), [0]);
        assert!(initial_audio_blocks(&[block("input_adapter")], &[], false).is_empty());
        assert!(initial_audio_blocks(&[], &[], false).is_empty());
        assert!(
            initial_audio_blocks(&[block("input_adapter"), block("audio")], &[], true).is_empty()
        );
    }

    #[test]
    fn branching_shares_recording_backing() {
        let original = RefineContext::Audio(vec![1; 1024].into());
        let left = original.clone();
        let right = original.clone();
        let (
            RefineContext::Audio(original),
            RefineContext::Audio(left),
            RefineContext::Audio(right),
        ) = (&original, &left, &right)
        else {
            panic!("expected audio")
        };
        assert!(std::sync::Arc::ptr_eq(original, left));
        assert!(std::sync::Arc::ptr_eq(original, right));
    }

    #[test]
    fn cycles_and_invalid_destinations_do_not_loop() {
        let blocks = [block("input_adapter"), block("audio")];
        assert_eq!(
            initial_audio_blocks(&blocks, &[(0, 0), (0, 99), (0, 1)], true),
            [1]
        );
    }

    #[test]
    fn branched_audio_reuses_only_selected_result_and_executes_other_with_original_audio() {
        let mut left = block("audio");
        left.model = "left".into();
        left.prompt = "left prompt".into();
        let mut right = block("audio");
        right.model = "right".into();
        right.prompt = "right prompt".into();
        let blocks = [block("input_adapter"), left, right];
        let selected = initial_audio_blocks(&blocks, &[(0, 1), (0, 2)], true)[0];
        let result = Some((selected, "left output".to_string()));
        let audio = RefineContext::Audio(vec![1, 2, 3].into());
        let mut calls = Vec::new();
        let outputs: Vec<_> = [1, 2]
            .into_iter()
            .map(|index| {
                preprocessed_text(index, &result)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        walk(&blocks[index], &audio, |block, wav| {
                            calls.push((block.model.clone(), block.prompt.clone(), wav.to_vec()));
                            Ok("right output".into())
                        })
                        .unwrap()
                    })
            })
            .collect();
        assert_eq!(outputs, ["left output", "right output"]);
        assert_eq!(
            calls,
            [("right".into(), "right prompt".into(), vec![1, 2, 3])]
        );
        assert!(walk(&blocks[2], &RefineContext::None, |_, _| unreachable!()).is_err());
    }

    #[test]
    fn finite_branches_execute_independently_when_first_provider_fails() {
        let mut first = block("audio");
        first.model = "first".into();
        let mut second = block("audio");
        second.model = "second".into();
        let blocks = [block("input_adapter"), first, second];
        let edges = [(0, 1), (0, 2)];
        let prepared = streaming_audio_result(&blocks, &edges, true, false, "unexpected".into());
        let wav = RefineContext::Audio(vec![1, 2, 3].into());
        let mut calls = Vec::new();
        let results: Vec<_> = initial_audio_blocks(&blocks, &edges, true)
            .into_iter()
            .map(|index| {
                assert!(preprocessed_text(index, &prepared).is_none());
                walk(&blocks[index], &wav, |block, bytes| {
                    calls.push((block.model.clone(), bytes.to_vec()));
                    if block.model == "first" {
                        Err(anyhow::anyhow!("provider failed"))
                    } else {
                        Ok("second result".into())
                    }
                })
            })
            .collect();
        assert!(results[0].is_err());
        assert_eq!(results[1].as_ref().unwrap(), "second result");
        assert_eq!(
            calls,
            [
                ("first".into(), vec![1, 2, 3]),
                ("second".into(), vec![1, 2, 3])
            ]
        );
        assert_eq!(
            streaming_audio_result(&blocks, &edges, true, true, "live".into()),
            Some((1, "live".into()))
        );
    }
}

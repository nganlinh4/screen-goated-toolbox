//! The music engine of Prompt DJ: Magenta RealTime 2 and the worker that plays it.

use super::ai_worker::{AiWorker, DeliveredFile, Delivery, State};

include!(concat!(env!("OUT_DIR"), "/live_music_delivery.rs"));

pub(crate) static WORKER: AiWorker = AiWorker {
    id: "live-music",
    contract: "windows-live-music-v1",
    executable: "bin/x64/sgt-live-music-worker.exe",
    model_dir: "models/mrt2-small",
    needs: &[
        "models/mrt2-small/composer.onnx",
        "models/mrt2-small/sound.onnx",
        "models/mrt2-small/vocabulary.json",
    ],
    compatible: speaks_our_protocol,
    built_in: &BUILT_IN,
    state: State::new(),
};

fn speaks_our_protocol(_version: &str, declared: Option<&str>) -> Result<(), &'static str> {
    if declared == Some(sgt_live_music_protocol::PROTOCOL) {
        Ok(())
    } else {
        Err("this app does not speak the music engine's protocol")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracked() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../component-delivery/windows/live-music-v1.json"
        ))
        .unwrap()
    }

    #[test]
    fn an_update_must_speak_the_protocol_of_this_app() {
        assert!(WORKER.parse(tracked()).is_ok());
        for protocol in [serde_json::Value::Null, "sgtm-v2".into()] {
            let mut other = tracked();
            other["component"]["protocol"] = protocol;
            assert!(WORKER.parse(other).is_err());
        }
    }

    #[test]
    fn the_package_carries_the_credits_for_the_music_model() {
        for name in ["NOTICE.txt", "CC-BY-4.0.txt"] {
            let path = format!("licenses/{name}");
            assert!(
                BUILT_IN.files.iter().any(|file| file.path == path),
                "{path}"
            );
        }
    }
}

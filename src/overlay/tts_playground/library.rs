//! The clip list is the durable source of truth. A bounded register holds
//! ownership proofs for newly written WAVs, including cleanup retries. Names
//! alone never authorize a delete, even inside the playground's directory.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use super::state::{CurrentClip, RecentClip};
use crate::api::tts::types::TtsCollectedAudio;
use crate::component_registry::{ensure_storage_directory, open_regular};
use crate::config::TtsMethod;
use crate::history::MediaProof;

const MAX_INDEX: u64 = 16 * 1024 * 1024;
const MAX_WAV: u64 = 128 * 1024 * 1024;
const MAX_PROOFS: usize = 128;
const INDEX: &str = "clips.json";
const OWNERSHIP: &str = "audio-ownership.json";

#[derive(Serialize, Deserialize, Clone)]
struct StoredClip {
    id: String,
    text: String,
    method: TtsMethod,
    voice_label: String,
    sample_rate: u32,
    duration_ms: u64,
    created_label: String,
    wav_file: String,
}

pub(super) struct Library {
    dir: PathBuf,
    _guards: Vec<File>,
    clips: Vec<StoredClip>,
    owned: BTreeMap<String, MediaProof>,
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        result => ensure!(result?.len() <= MAX_INDEX),
    }
    let file = open_regular(path)?;
    let mut data = Vec::new();
    file.take(MAX_INDEX + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= MAX_INDEX);
    Ok(Some(serde_json::from_slice(&data)?))
}

fn audio_name(name: &str) -> bool {
    name.strip_suffix(".wav")
        .and_then(|stem| {
            stem.strip_prefix("clip-")
                .or_else(|| stem.strip_prefix("mic_"))
        })
        .is_some_and(|digits| {
            !digits.is_empty()
                && digits.len() <= 39
                && digits.bytes().all(|value| value.is_ascii_digit())
        })
}

impl Library {
    pub(super) fn directory() -> PathBuf {
        crate::paths::app_runtime_config_dir().join("tts_playground")
    }

    pub(super) fn open() -> Result<Self> {
        Self::open_at(Self::directory())
    }

    fn open_at(dir: PathBuf) -> Result<Self> {
        let guards = ensure_storage_directory(&dir)?;
        let owned: BTreeMap<String, MediaProof> =
            read_json(&dir.join(OWNERSHIP))?.unwrap_or_default();
        ensure!(owned.len() <= MAX_PROOFS && owned.keys().all(|name| audio_name(name)));
        let clips = read_json::<Vec<StoredClip>>(&dir.join(INDEX))?;
        ensure!(
            clips.is_some()
                || !owned
                    .keys()
                    .any(|name| name.starts_with("clip-")
                        && dir.join(name).try_exists().unwrap_or(true)),
            "Cannot reconcile audio without a clip index"
        );
        let clips = clips.unwrap_or_default();
        let mut filenames = BTreeSet::new();
        for clip in &clips {
            ensure!(
                audio_name(&clip.wav_file)
                    && clip.wav_file.starts_with("clip-")
                    && clip.wav_file == format!("{}.wav", clip.id.replace('_', "-"))
                    && filenames.insert(&clip.wav_file),
                "Invalid clip index"
            );
        }
        Ok(Self {
            dir,
            _guards: guards,
            clips,
            owned,
        })
    }

    pub(super) fn snapshot(&self) -> Vec<RecentClip> {
        self.clips
            .iter()
            .map(|row| RecentClip {
                id: row.id.clone(),
                text: row.text.clone(),
                voice_label: row.voice_label.clone(),
                created_label: row.created_label.clone(),
                duration_sec: row.duration_ms as f32 / 1000.0,
            })
            .collect()
    }

    pub(super) fn audio(&self, id: &str) -> Result<TtsCollectedAudio> {
        let row = self
            .clips
            .iter()
            .find(|row| row.id == id)
            .ok_or_else(|| anyhow::anyhow!("Clip no longer in the library"))?;
        let mut file = open_regular(&self.dir.join(&row.wav_file))?;
        ensure!(file.metadata()?.len() <= MAX_WAV);
        let mut wav_data = Vec::new();
        (&mut file).take(MAX_WAV + 1).read_to_end(&mut wav_data)?;
        ensure!(wav_data.len() as u64 <= MAX_WAV);
        if let Some(proof) = self.owned.get(&row.wav_file) {
            ensure!(proof.matches(&file, &wav_data)?, "Stored audio changed");
        }
        let pcm_samples = decode_wav_to_24khz_mono(&wav_data).map_err(anyhow::Error::msg)?;
        Ok(TtsCollectedAudio {
            wav_data,
            pcm_samples,
            sample_rate: crate::api::tts::types::SOURCE_SAMPLE_RATE,
            duration_ms: row.duration_ms,
        })
    }

    fn publish_audio(
        &mut self,
        name: &str,
        data: &[u8],
        publish: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        ensure!(audio_name(name) && !self.owned.contains_key(name));
        ensure!(self.owned.len() < MAX_PROOFS, "Audio cleanup is blocked");
        ensure!(
            data.len() as u64 <= MAX_WAV,
            "Audio exceeds the recent clip cache limit"
        );
        let path = self.dir.join(name);
        MediaProof::publish_new(&path, data, |proof| {
            self.owned.insert(name.into(), proof.clone());
            crate::atomic_json::write_json_atomic(&self.dir.join(OWNERSHIP), &self.owned)?;
            publish(&path)
        })
    }

    pub(super) fn add(
        &mut self,
        current: &CurrentClip,
        method: TtsMethod,
        audio: &TtsCollectedAudio,
        limit: usize,
    ) -> Result<()> {
        let name = format!("{}.wav", current.id);
        ensure!(name.starts_with("clip-") && !self.clips.iter().any(|row| row.wav_file == name));
        let mut next = vec![StoredClip {
            id: current.id.clone(),
            text: current.text.clone(),
            method,
            voice_label: current.voice_label.clone(),
            sample_rate: current.sample_rate,
            duration_ms: audio.duration_ms,
            created_label: current.created_label.clone(),
            wav_file: name.clone(),
        }];
        next.extend(self.clips.iter().take(limit.saturating_sub(1)).cloned());
        let db = self.dir.join(INDEX);
        self.publish_audio(&name, &audio.wav_data, |_| write_index(&db, &next))?;
        self.clips = next;
        Ok(())
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&str) -> bool, limit: usize) -> Result<()> {
        let next = self
            .clips
            .iter()
            .filter(|row| keep(&row.id))
            .take(limit)
            .cloned()
            .collect::<Vec<_>>();
        if next.len() != self.clips.len() {
            write_index(&self.dir.join(INDEX), &next)?;
            self.clips = next;
        }
        Ok(())
    }

    pub(super) fn microphone(
        &mut self,
        samples: &[i16],
        publish: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)
            .map_err(|err| anyhow::anyhow!("Audio identity unavailable: {err}"))?;
        let name = format!("mic_{}.wav", u128::from_ne_bytes(bytes));
        self.publish_audio(
            &name,
            &crate::api::audio::encode_wav(samples, 16_000, 1),
            publish,
        )
    }

    /// Called only after loading or committing both the referenced list and
    /// the selected source. A busy file keeps its proof until a later pass.
    pub(super) fn reconcile(&mut self, source: &Path) {
        let before = self.owned.len();
        let source = source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        self.owned.retain(|name, proof| {
            if name.eq_ignore_ascii_case(source)
                || self.clips.iter().any(|row| &row.wav_file == name)
            {
                return true;
            }
            match proof.remove_unchanged(&self.dir.join(name)) {
                Ok(()) => false,
                Err(error) if error.kind() == ErrorKind::NotFound => false,
                // A failed identity or digest check permanently disowns the file.
                Err(error) if error.kind() == ErrorKind::InvalidData => false,
                Err(_) => true,
            }
        });
        if before != self.owned.len()
            && let Err(error) =
                crate::atomic_json::write_json_atomic(&self.dir.join(OWNERSHIP), &self.owned)
        {
            crate::log_info!("[TTS Playground] Audio cleanup will retry: {error}");
        }
    }
}

fn write_index(path: &Path, rows: &[StoredClip]) -> Result<()> {
    let bytes = serde_json::to_vec(rows)?;
    ensure!(
        bytes.len() as u64 <= MAX_INDEX,
        "Recent clips exceed the library storage limit"
    );
    crate::atomic_json::write_bytes_atomic(path, &bytes)?;
    Ok(())
}

fn decode_wav_to_24khz_mono(wav_data: &[u8]) -> Result<Vec<i16>, String> {
    let cursor = std::io::Cursor::new(wav_data);
    let reader = hound::WavReader::new(cursor).map_err(|err| err.to_string())?;
    let spec = reader.spec();
    if spec.channels == 0 || !(8_000..=384_000).contains(&spec.sample_rate) {
        return Err("Invalid stored audio format".into());
    }

    let samples: Vec<i16> = match spec.sample_format {
        hound::SampleFormat::Int => reader
            .into_samples::<i16>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| err.to_string())?,
        hound::SampleFormat::Float => reader
            .into_samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| err.to_string())?
            .into_iter()
            .map(|sample| (sample * i16::MAX as f32).clamp(-32768.0, 32767.0) as i16)
            .collect(),
    };

    let mono = if spec.channels > 1 {
        samples
            .chunks(spec.channels as usize)
            .map(|chunk| {
                let sum: i32 = chunk.iter().map(|sample| *sample as i32).sum();
                (sum / chunk.len() as i32) as i16
            })
            .collect()
    } else {
        samples
    };

    if spec.sample_rate == crate::api::tts::types::SOURCE_SAMPLE_RATE {
        Ok(mono)
    } else {
        Ok(crate::api::tts::worker::resample_audio(
            &mono,
            spec.sample_rate,
            crate::api::tts::types::SOURCE_SAMPLE_RATE,
        ))
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::model_config::{ModelConfig, ModelType, get_all_models_with_ollama, model_is_non_llm};

pub struct Credentials {
    groq: CredentialPool,
    gemini: CredentialPool,
    openrouter: CredentialPool,
    nvidia: CredentialPool,
}

struct CredentialPool {
    values: Vec<String>,
    next: AtomicUsize,
}

#[derive(Clone, Copy)]
pub struct Suites {
    pub text: bool,
    pub coordinate: bool,
    pub ocr: bool,
}

pub fn model_filter() -> Option<HashSet<String>> {
    comma_filter("CATALOG_BENCH_MODELS")
}

pub fn provider_filter() -> Option<HashSet<String>> {
    comma_filter("CATALOG_BENCH_PROVIDERS")
}

fn comma_filter(name: &str) -> Option<HashSet<String>> {
    let values = std::env::var(name).ok()?;
    let values = values
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect::<HashSet<_>>();
    (!values.is_empty()).then_some(values)
}

pub fn resume_inputs() -> Vec<PathBuf> {
    std::env::var_os("CATALOG_BENCH_RESUME_INPUTS")
        .map(|value| {
            value
                .to_string_lossy()
                .split(';')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

pub fn select_models(
    model_type: ModelType,
    filter: Option<&HashSet<String>>,
    providers: Option<&HashSet<String>>,
    credentials: &Credentials,
) -> Vec<ModelConfig> {
    let nvidia_offered = crate::model_feed::store::cached().map(|feed| {
        crate::model_feed::ranked_models(&feed)
            .into_iter()
            .map(|model| model.id.clone())
            .collect::<HashSet<_>>()
    });
    get_all_models_with_ollama()
        .into_iter()
        .filter(|model| model.enabled && model.model_type == model_type)
        .filter(|model| !model_is_non_llm(&model.id))
        .filter(|model| !model.search_tool_enabled_by_default)
        .filter(|model| {
            let runnable = model.provider != "nvidia"
                || nvidia_offered
                    .as_ref()
                    .is_none_or(|offered| offered.contains(&model.full_name));
            if !runnable {
                println!(
                    "BENCH_SKIP model={} provider={} reason=verified_feed_withheld",
                    model.id, model.provider
                );
            }
            runnable
        })
        .filter(|model| providers.is_none_or(|values| values.contains(&model.provider)))
        .filter(|model| {
            filter.is_none_or(|ids| ids.contains(&model.id) || ids.contains(&model.full_name))
        })
        .filter(|model| {
            let available = credentials.supports(&model.provider);
            if !available {
                println!(
                    "BENCH_SKIP model={} provider={} reason=credential_or_runtime_unavailable",
                    model.id, model.provider
                );
            }
            available
        })
        .collect()
}

pub fn ensure_selection(
    suites: Suites,
    text: &[ModelConfig],
    vision: &[ModelConfig],
) -> Result<()> {
    if suites.text && text.is_empty() {
        bail!("no available text models matched the benchmark selection");
    }
    if (suites.coordinate || suites.ocr) && vision.is_empty() {
        bail!("no available vision models matched the benchmark selection");
    }
    Ok(())
}

impl Credentials {
    pub fn load() -> Result<Self> {
        let config = crate::APP
            .lock()
            .ok()
            .map(|app| app.config.clone())
            .unwrap_or_default();
        Ok(Self {
            groq: CredentialPool::load("GROQ_API_KEY", &config.api_key)?,
            gemini: CredentialPool::load("GEMINI_API_KEY", &config.gemini_api_key)?,
            openrouter: CredentialPool::load("OPENROUTER_API_KEY", &config.openrouter_api_key)?,
            nvidia: CredentialPool::load("NVIDIA_API_KEY", &config.nvidia_api_key)?,
        })
    }

    pub fn supports(&self, provider: &str) -> bool {
        match provider {
            "google" | "gemini-live" => !self.gemini.is_empty(),
            "groq" => !self.groq.is_empty(),
            "openrouter" => !self.openrouter.is_empty(),
            "nvidia" => !self.nvidia.is_empty(),
            "google-gtx" | "taalas" | "ollama" => true,
            _ => false,
        }
    }

    /// The Groq key for this attempt. Only a Groq model consumes one, and for
    /// those the rotated value arrives through [`Self::with_provider_key`].
    pub fn groq_key_for<'a>(provider: &str, provider_key: &'a str) -> &'a str {
        if provider == "groq" { provider_key } else { "" }
    }

    /// How many Groq credentials are in rotation, for probes that report it.
    pub fn groq_pool_size(&self) -> usize {
        self.groq.values.len()
    }

    pub fn with_provider_key<T>(&self, provider: &str, operation: impl FnOnce(&str) -> T) -> T {
        match provider {
            "google" | "gemini-live" => {
                let key = self.gemini.next();
                crate::api::provider_credentials::with_override("GEMINI_API_KEY", key, || {
                    operation(key)
                })
            }
            "groq" => {
                let key = self.groq.next();
                crate::api::provider_credentials::with_override("GROQ_API_KEY", key, || {
                    operation(key)
                })
            }
            "openrouter" => {
                let key = self.openrouter.next();
                crate::api::provider_credentials::with_override("OPENROUTER_API_KEY", key, || {
                    operation("")
                })
            }
            "nvidia" => {
                let key = self.nvidia.next();
                crate::api::provider_credentials::with_override("NVIDIA_API_KEY", key, || {
                    operation(key)
                })
            }
            _ => operation(self.gemini.first()),
        }
    }
}

impl CredentialPool {
    fn load(primary_name: &str, saved: &str) -> Result<Self> {
        if crate::paths::runtime_state_root().is_some() {
            let saved = saved.trim();
            return Ok(Self::from_values(if saved.is_empty() {
                Vec::new()
            } else {
                vec![saved.to_string()]
            }));
        }
        let mut values = Vec::new();
        let primary =
            environment_or_dotenv(primary_name).unwrap_or_else(|| saved.trim().to_string());
        if !primary.is_empty() {
            values.push(primary);
        }
        for suffix in credential_slots(primary_name) {
            let name = format!("{primary_name}_{suffix}");
            if let Some(value) = environment_or_dotenv(&name)
                && !values.contains(&value)
            {
                values.push(value);
            }
        }
        values.extend(json_credential_values(primary_name)?);
        let mut unique = Vec::new();
        for value in values {
            if !unique.contains(&value) {
                unique.push(value);
            }
        }
        Ok(Self::from_values_with_offset(
            unique,
            benchmark_shard_index(),
        ))
    }

    fn empty() -> Self {
        Self::from_values(Vec::new())
    }

    fn from_values(values: Vec<String>) -> Self {
        Self::from_values_with_offset(values, 0)
    }

    fn from_values_with_offset(values: Vec<String>, offset: usize) -> Self {
        Self {
            values,
            next: AtomicUsize::new(offset),
        }
    }

    fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    fn first(&self) -> &str {
        self.values.first().map(String::as_str).unwrap_or("")
    }

    /// The next key in rotation, or an empty key when the pool is empty so the
    /// provider reports missing credentials instead of the runner panicking.
    fn next(&self) -> &str {
        if self.values.is_empty() {
            return "";
        }
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        &self.values[index % self.values.len()]
    }
}

fn json_credential_values(primary_name: &str) -> Result<Vec<String>> {
    let name = format!("{primary_name}S_JSON");
    let Some(raw) = environment_or_dotenv(&name) else {
        return Ok(Vec::new());
    };
    let values: Vec<String> = serde_json::from_str(&raw)
        .with_context(|| format!("parse {name} as a JSON string array"))?;
    ensure!(
        values.iter().all(|value| !value.trim().is_empty()),
        "{name} contains a blank credential"
    );
    Ok(values)
}

fn benchmark_shard_index() -> usize {
    std::env::var("CATALOG_BENCH_SHARD_INDEX")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn credential_slots(primary_name: &str) -> BTreeSet<usize> {
    let mut slots = std::env::vars()
        .filter_map(|(name, _)| credential_slot(&name, primary_name))
        .collect::<BTreeSet<_>>();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".env");
    if let Ok(contents) = std::fs::read_to_string(path) {
        slots.extend(dotenv_credential_slots(&contents, primary_name));
    }
    slots
}

fn dotenv_credential_slots(contents: &str, primary_name: &str) -> BTreeSet<usize> {
    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim().strip_prefix("export ").unwrap_or(line.trim());
            let (name, _) = line.split_once('=')?;
            credential_slot(name.trim(), primary_name)
        })
        .collect()
}

fn credential_slot(name: &str, primary_name: &str) -> Option<usize> {
    let suffix = name.strip_prefix(primary_name)?.strip_prefix('_')?;
    let slot = suffix.parse::<usize>().ok()?;
    (slot >= 2 && suffix == slot.to_string()).then_some(slot)
}

fn environment_or_dotenv(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".env");
            let contents = std::fs::read_to_string(path).ok()?;
            dotenv_value(&contents, name)
        })
}

fn dotenv_value(contents: &str, name: &str) -> Option<String> {
    contents.lines().find_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (candidate, value) = line.split_once('=')?;
        if candidate.trim() != name {
            return None;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .or_else(|| {
                value
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
            })
            .unwrap_or(value)
            .trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

impl Suites {
    pub fn from_env() -> Result<Self> {
        let Some(value) = std::env::var("CATALOG_BENCH_SUITES").ok() else {
            return Ok(Self {
                text: true,
                coordinate: true,
                ocr: true,
            });
        };
        let selected: HashSet<_> = value
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .collect();
        for suite in &selected {
            ensure!(
                ["text", "coordinate", "ocr"].contains(suite),
                "unknown benchmark suite: {suite}"
            );
        }
        ensure!(!selected.is_empty(), "CATALOG_BENCH_SUITES cannot be empty");
        Ok(Self {
            text: selected.contains("text"),
            coordinate: selected.contains("coordinate"),
            ocr: selected.contains("ocr"),
        })
    }
}

pub struct Pacer {
    min_interval: Duration,
    groq_credential_count: usize,
    last_call: HashMap<String, Instant>,
}

const OPENROUTER_FREE_MIN_INTERVAL: Duration = Duration::from_millis(3_100);
/// Groq's Free Plan allows ten requests a minute per organization and model.
const GROQ_TEXT_PER_CREDENTIAL_INTERVAL: Duration = Duration::from_millis(6_500);
const GROQ_VISION_PER_CREDENTIAL_INTERVAL: Duration = Duration::from_secs(31);

impl Pacer {
    pub fn from_env(credentials: &Credentials) -> Result<Self> {
        let milliseconds = std::env::var("CATALOG_BENCH_MIN_INTERVAL_MS")
            .unwrap_or_else(|_| "2500".to_string())
            .parse::<u64>()
            .context("parse CATALOG_BENCH_MIN_INTERVAL_MS")?;
        Ok(Self {
            min_interval: Duration::from_millis(milliseconds),
            groq_credential_count: credentials.groq_pool_size(),
            last_call: HashMap::new(),
        })
    }

    pub fn wait(&mut self, model: &ModelConfig) {
        let scope = self.scope(model);
        if let Some(previous) = self.last_call.get(&scope) {
            std::thread::sleep(self.interval_for(model).saturating_sub(previous.elapsed()));
        }
        self.last_call.insert(scope, Instant::now());
    }

    fn scope(&self, model: &ModelConfig) -> String {
        if model.provider == "openrouter" {
            model.provider.clone()
        } else {
            format!("{}:{}", model.provider, model.full_name)
        }
    }

    fn interval_for(&self, model: &ModelConfig) -> Duration {
        match (model.provider.as_str(), model.model_type) {
            ("openrouter", _) => self.min_interval.max(OPENROUTER_FREE_MIN_INTERVAL),
            ("groq", ModelType::Vision) => self.groq_interval(GROQ_VISION_PER_CREDENTIAL_INTERVAL),
            ("groq", _) => self.groq_interval(GROQ_TEXT_PER_CREDENTIAL_INTERVAL),
            _ => self.min_interval,
        }
    }

    fn groq_interval(&self, per_credential: Duration) -> Duration {
        let credentials = u32::try_from(self.groq_credential_count.max(1)).unwrap_or(u32::MAX);
        self.min_interval.max(per_credential / credentials)
    }
}

pub fn request_timeout() -> Result<Option<Duration>> {
    std::env::var("CATALOG_BENCH_REQUEST_TIMEOUT_SECS")
        .ok()
        .map(|value| {
            value
                .parse::<u64>()
                .context("parse CATALOG_BENCH_REQUEST_TIMEOUT_SECS")
        })
        .transpose()
        .map(|seconds| seconds.map(Duration::from_secs))
}

pub fn output_dir() -> PathBuf {
    std::env::var_os("CATALOG_BENCH_OUTPUT").map_or_else(
        || {
            history_root().join("runs").join(format!(
                "{}-{}",
                chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f"),
                std::process::id()
            ))
        },
        PathBuf::from,
    )
}

pub fn history_root() -> PathBuf {
    std::env::var_os("CATALOG_BENCH_HISTORY_ROOT")
        .filter(|path| !path.is_empty())
        .map_or_else(default_history_root, PathBuf::from)
}

pub(super) fn default_history_root() -> PathBuf {
    dirs::data_local_dir()
        .expect("local application data directory")
        .join("SGT-Development/checkpoints/catalog-benchmark")
}

#[cfg(test)]
mod tests;

//! Sends the inputs of a preset day through the real models.
//! `scripts/preset_day.py` writes the plan and reads the results.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use serde_json::json;

use super::headless::{Input, run};
use crate::api::provider_credentials::resolve;
use crate::catalog_benchmark::setup::Credentials;
use crate::config::preset::defaults::default_preset;
use crate::config::{Config, Preset};

const TIME_LIMIT: Duration = Duration::from_secs(240);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    /// One JSON line per case.
    results: PathBuf,
    /// How many presets run at the same time.
    workers: usize,
    /// Asks this model instead of the one the catalog names.
    #[serde(default)]
    replace_models: std::collections::HashMap<String, String>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    preset: String,
    image: Option<PathBuf>,
    audio: Option<PathBuf>,
    text: Option<String>,
    /// What the user types in a preset that asks first.
    request: Option<String>,
    /// The language of the user, when it is not the one new installations get.
    language: Option<String>,
}

impl Case {
    fn preset(&self, plan: &Plan) -> Preset {
        let mut preset = default_preset(&self.preset);
        for block in &mut preset.blocks {
            if let Some(model) = plan.replace_models.get(&block.model) {
                block.model.clone_from(model);
            }
            if let Some(language) = &self.language {
                if block.selected_language == "Vietnamese" {
                    block.selected_language.clone_from(language);
                }
                for value in block.language_vars.values_mut() {
                    if value == "Vietnamese" {
                        value.clone_from(language);
                    }
                }
            }
        }
        match &self.request {
            Some(request) => preset.with_request(request),
            None => preset,
        }
    }

    fn input(&self) -> Result<Input> {
        let read = |path: &PathBuf| {
            std::fs::read(path).with_context(|| format!("reading {}", path.display()))
        };
        match (&self.image, &self.audio, &self.text) {
            (Some(image), None, None) => Ok(Input::Image(read(image)?)),
            (None, Some(audio), None) => Ok(Input::Audio(read(audio)?)),
            (None, None, Some(text)) => Ok(Input::Text(text.clone())),
            _ => anyhow::bail!("{} needs an image, an audio or a text", self.id),
        }
    }
}

/// A configuration as a new installation has it, with the next key of each pool.
fn config_with_keys(credentials: &Credentials) -> Config {
    let key = |provider, name| {
        if credentials.supports(provider) {
            credentials.with_provider_key(provider, |_| resolve(name, ""))
        } else {
            String::new()
        }
    };
    Config {
        api_key: key("groq", "GROQ_API_KEY"),
        gemini_api_key: key("google", "GEMINI_API_KEY"),
        openrouter_api_key: key("openrouter", "OPENROUTER_API_KEY"),
        nvidia_api_key: key("nvidia", "NVIDIA_API_KEY"),
        use_openrouter: credentials.supports("openrouter"),
        use_nvidia: credentials.supports("nvidia"),
        ..Default::default()
    }
}

#[test]
#[ignore = "requires PRESET_DAY_PLAN and provider credentials; sends the inputs to the real models"]
fn preset_day() -> Result<()> {
    let plan = std::env::var("PRESET_DAY_PLAN").context("run scripts/preset_day.py")?;
    let plan: Plan = serde_json::from_slice(&std::fs::read(plan)?)?;
    ensure!((1..=8).contains(&plan.workers), "1 to 8 workers");
    let credentials = Credentials::load()?;
    if credentials.supports("nvidia") {
        crate::model_feed::store::refresh()?;
    }
    let results = Mutex::new(std::fs::File::create(&plan.results)?);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..plan.workers {
            scope.spawn(|| {
                while let Some(case) = plan.cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let config = config_with_keys(&credentials);
                    // Some providers read their key from the app instead of the request.
                    crate::APP.lock().unwrap().config = config.clone();
                    let outcome = case.input().and_then(|input| {
                        run(&case.preset(&plan), input, config, None, TIME_LIMIT)
                    });
                    let line = match outcome {
                        Ok(steps) => json!({"case": case.id, "steps": steps}),
                        Err(error) => json!({"case": case.id, "error": format!("{error:#}")}),
                    };
                    writeln!(results.lock().unwrap(), "{line}").unwrap();
                }
            });
        }
    });
    Ok(())
}

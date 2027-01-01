use super::{
    catalog::ReaderSpec,
    reader::{Reader, configured_dictionary},
};
use crate::runtime::Runtime;
use anyhow::{Context, Result};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// One catalog reader whose model loads when it is first needed. Its alphabet is
/// always known, because choosing between two readings depends on it.
pub(super) struct Slot {
    runtime: Runtime,
    root: PathBuf,
    spec: ReaderSpec,
    alphabet: HashSet<char>,
    reader: Option<Reader>,
}

impl Slot {
    /// Loads the model immediately when `eager`, or when only the model itself
    /// carries the dictionary.
    pub fn open(runtime: &Runtime, root: &Path, spec: ReaderSpec, eager: bool) -> Result<Self> {
        let dictionary = configured_dictionary(root, &spec)?;
        let mut reader = (eager || dictionary.is_none())
            .then(|| Reader::load(runtime, root, &spec))
            .transpose()?;
        if eager && let Some(reader) = &mut reader {
            reader.warm()?;
        }
        let tokens = match (&dictionary, &reader) {
            (Some(tokens), _) => tokens.as_slice(),
            (None, Some(reader)) => reader.characters(),
            (None, None) => &[],
        };
        let mut alphabet = tokens
            .iter()
            .flat_map(|token| token.chars())
            .collect::<HashSet<_>>();
        alphabet.insert(' ');
        Ok(Self {
            runtime: runtime.clone(),
            root: root.to_path_buf(),
            spec,
            alphabet,
            reader,
        })
    }

    pub fn name(&self) -> &str {
        &self.spec.id
    }

    pub fn alphabet(&self) -> HashSet<char> {
        self.alphabet.clone()
    }

    pub fn reader(&mut self) -> Result<&mut Reader> {
        if self.reader.is_none() {
            let started = std::time::Instant::now();
            self.reader = Some(Reader::load(&self.runtime, &self.root, &self.spec)?);
            eprintln!(
                "[DetectorPerf] reader={} load_ms={:.1}",
                self.spec.id,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        self.reader.as_mut().context("reader was not loaded")
    }
}

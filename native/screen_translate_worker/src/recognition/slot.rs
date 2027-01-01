use super::{catalog::ReaderSpec, dictionary, reader::Reader};
use crate::engine::Engine;
use anyhow::{Context, Result};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// One catalog reader whose model loads when it is first needed. Its alphabet is
/// always known, because choosing between two readings depends on it.
pub(super) struct Slot {
    engine: Engine,
    root: PathBuf,
    spec: ReaderSpec,
    alphabet: HashSet<char>,
    reader: Option<Reader>,
}

impl Slot {
    /// Loads the model immediately when `eager`, or when only the model itself
    /// carries the dictionary.
    pub fn open(engine: &Engine, root: &Path, spec: ReaderSpec, eager: bool) -> Result<Self> {
        let dictionary = dictionary::configured(root, &spec)?;
        let mut reader = (eager || dictionary.is_none())
            .then(|| Reader::load(engine, root, &spec))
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
            engine: engine.clone(),
            root: root.to_path_buf(),
            spec,
            alphabet,
            reader,
        })
    }

    pub fn name(&self) -> &str {
        &self.spec.id
    }

    /// Whether this reader also looks at lines that merely hint at its script.
    pub fn is_hinted(&self) -> bool {
        self.spec.hint.is_some()
    }

    pub fn alphabet(&self) -> HashSet<char> {
        self.alphabet.clone()
    }

    pub fn reader(&mut self) -> Result<&mut Reader> {
        if self.reader.is_none() {
            let started = std::time::Instant::now();
            self.reader = Some(Reader::load(&self.engine, &self.root, &self.spec)?);
            eprintln!(
                "[DetectorPerf] reader={} load_ms={:.1}",
                self.spec.id,
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
        self.reader.as_mut().context("reader was not loaded")
    }
}

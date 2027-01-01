//! What words mean to the music model. Three small models, read from one file.

mod mapper;
mod namer;
mod reader;

use super::{layers::Hands, tables::Tables, team::Team};
use crate::score::Style;
use anyhow::Result;
use mapper::Mapper;
use namer::Namer;
use reader::Reader;

pub(super) struct Meaning {
    hands: Hands,
    reader: Reader,
    mapper: Mapper,
    namer: Namer,
}

impl Meaning {
    pub(super) fn load(tables: &Tables, team: Team) -> Result<Self> {
        Ok(Self {
            hands: Hands::new(team),
            reader: Reader::load(tables)?,
            mapper: Mapper::load(tables)?,
            namer: Namer::load(tables)?,
        })
    }

    /// What a text means, from its word pieces.
    pub(super) fn read(&mut self, pieces: &[i32]) -> Result<Vec<f32>> {
        self.reader.read(&mut self.hands, pieces)
    }

    /// The sound that belongs to a meaning.
    pub(super) fn map(&mut self, meaning: &[f32]) -> Vec<f32> {
        self.mapper.map(&mut self.hands, meaning)
    }

    /// The tokens for a sound that has the length one.
    pub(super) fn name(&mut self, sound: &[f32]) -> Style {
        self.namer.name(&mut self.hands, sound)
    }
}

#[cfg(test)]
mod reference_tests;

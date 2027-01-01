//! What the models of one request have answered so far.
//!
//! Nothing here knows about the network or about model health, so a test can play any
//! sequence of good and broken answers.

use std::collections::HashSet;

use anyhow::{Error, Result};

use super::TranslationOutcome;
use crate::overlay::screen_translate::contract::{
    DetectedTextRegion, TranslationDocument, TranslationRegion, sort_regions,
};
use crate::overlay::screen_translate::request::completed_response;
use crate::overlay::screen_translate::stream_parser::TranslationStreamParser;
use crate::overlay::screen_translate::translation_validation::{
    SecondOpinion, copies_for_recovery, is_unconfirmed_copy, retain_equivalent_draft,
};

pub(super) struct Answers<'a> {
    candidates: &'a [DetectedTextRegion],
    accepted: Vec<TranslationRegion>,
    covered: HashSet<u16>,
    /// Unchanged answers that wait for another model to look at them.
    copied: Vec<TranslationRegion>,
    second_opinion: SecondOpinion,
}

/// The answer of one model while it arrives.
pub(super) struct Attempt<'p> {
    pending: &'p [DetectedTextRegion],
    parser: TranslationStreamParser<'p>,
    streamed: Vec<TranslationRegion>,
    /// Unchanged texts wait for the next model instead of being shown.
    holds_copies: bool,
}

impl Attempt<'_> {
    pub(super) fn rejected_count(&self) -> usize {
        self.parser.rejected_count()
    }
}

pub(super) enum Verdict {
    Complete(TranslationDocument),
    Incomplete {
        error: Error,
        /// The answer itself was whole; only its unchanged texts need a second look.
        healthy: bool,
    },
}

impl<'a> Answers<'a> {
    pub(super) fn new(candidates: &'a [DetectedTextRegion]) -> Self {
        Self {
            candidates,
            accepted: Vec::new(),
            covered: HashSet::new(),
            copied: Vec::new(),
            second_opinion: SecondOpinion::default(),
        }
    }

    pub(super) fn accepted(&self) -> &[TranslationRegion] {
        &self.accepted
    }

    pub(super) fn copied(&self) -> &[TranslationRegion] {
        &self.copied
    }

    /// The units that still need a translation, in the order of the request.
    pub(super) fn pending(&self) -> Vec<DetectedTextRegion> {
        self.candidates
            .iter()
            .filter(|candidate| !self.covered.contains(&candidate.id))
            .cloned()
            .collect()
    }

    pub(super) fn complete(&self) -> Option<TranslationDocument> {
        self.candidates
            .iter()
            .all(|candidate| self.covered.contains(&candidate.id))
            .then(|| self.document())
    }

    pub(super) fn begin<'p>(
        &mut self,
        pending: &'p [DetectedTextRegion],
        another_model: impl FnOnce() -> bool,
    ) -> Attempt<'p> {
        Attempt {
            pending,
            parser: TranslationStreamParser::new(pending),
            streamed: Vec::with_capacity(pending.len()),
            holds_copies: self.second_opinion.is_due(&self.copied, another_model),
        }
    }

    /// Takes the next piece of an answer and shows every translation that it completes.
    pub(super) fn receive(
        &mut self,
        attempt: &mut Attempt<'_>,
        chunk: &str,
        show: &mut impl FnMut(TranslationRegion),
    ) {
        for (_, region) in attempt.parser.push(chunk) {
            let region = retain_equivalent_draft(region, &self.copied);
            attempt.streamed.push(region.clone());
            // Hold copies until we know whether a recovery is needed.
            // Equality alone never rejects an individual translation.
            if !(attempt.holds_copies && is_unconfirmed_copy(&region)) {
                self.accept(region, show);
            }
        }
    }

    /// Judges the whole answer once its transport has ended, well or badly.
    pub(super) fn finish(
        &mut self,
        attempt: &mut Attempt<'_>,
        transport: Result<String>,
        show: &mut impl FnMut(TranslationRegion),
    ) -> Verdict {
        let streamed = std::mem::take(&mut attempt.streamed);
        let streamed_copies = streamed
            .iter()
            .filter(|region| attempt.holds_copies && is_unconfirmed_copy(region))
            .cloned()
            .collect();
        let response =
            transport.and_then(|response| completed_response(&response, attempt.pending, streamed));
        if attempt.holds_copies {
            self.copied = match &response {
                Ok(document) => copies_for_recovery(&document.regions, attempt.pending.len()),
                Err(_) => streamed_copies,
            };
        }
        let whole = response
            .as_ref()
            .is_ok_and(|document| document.regions.len() >= attempt.pending.len());
        let error = match response {
            Ok(document) => {
                for region in document.regions {
                    let waits = attempt.holds_copies
                        && self.copied.iter().any(|draft| draft.id == region.id);
                    if !waits {
                        let region = retain_equivalent_draft(region, &self.copied);
                        self.accept(region, show);
                    }
                }
                None
            }
            Err(error) => Some(error),
        };
        if let Some(document) = self.complete() {
            return Verdict::Complete(document);
        }
        Verdict::Incomplete {
            error: error.unwrap_or_else(|| self.unresolved_error(attempt)),
            healthy: whole && attempt.holds_copies && !self.copied.is_empty(),
        }
    }

    /// Ends a review that failed: the copies it was asked about are shown as they are.
    /// Returns the outcome when nothing else is missing.
    pub(super) fn settle_review(
        &mut self,
        attempt: &Attempt<'_>,
        show: &mut impl FnMut(TranslationRegion),
    ) -> Option<TranslationOutcome> {
        if attempt.holds_copies || self.copied.is_empty() {
            return None;
        }
        let outcome = self.give_up(show);
        outcome.unresolved.is_empty().then_some(outcome)
    }

    /// Everything there is when no model is left. Missing units stay missing.
    pub(super) fn give_up(
        &mut self,
        show: &mut impl FnMut(TranslationRegion),
    ) -> TranslationOutcome {
        for region in std::mem::take(&mut self.copied) {
            self.accept(region, show);
        }
        TranslationOutcome {
            document: self.document(),
            unresolved: self.pending().iter().map(|unit| unit.id).collect(),
            cause: None,
        }
    }

    fn document(&self) -> TranslationDocument {
        let mut regions = self.accepted.clone();
        sort_regions(&mut regions, self.candidates);
        TranslationDocument { regions }
    }

    fn unresolved_error(&self, attempt: &Attempt<'_>) -> Error {
        let unresolved = self
            .pending()
            .iter()
            .map(|unit| unit.id)
            .collect::<Vec<_>>();
        anyhow::anyhow!(
            "translation response left {} region(s) unresolved {unresolved:?}; rejected {} malformed streamed region(s)",
            unresolved.len(),
            attempt.rejected_count()
        )
    }

    /// The first translation of a unit stays; later ones and unknown units are ignored.
    fn accept(&mut self, region: TranslationRegion, show: &mut impl FnMut(TranslationRegion)) {
        let unusable = region.member_ids.is_empty()
            || region.member_ids.iter().any(|id| {
                self.covered.contains(id)
                    || !self.candidates.iter().any(|candidate| candidate.id == *id)
            });
        if unusable {
            return;
        }
        self.covered.extend(region.member_ids.iter().copied());
        self.accepted.push(region.clone());
        show(region);
    }
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;

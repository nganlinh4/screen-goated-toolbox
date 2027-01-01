use super::catalog::{self, Catalog};
use super::router_preprocess::preprocess;
use crate::engine::{Engine, Input, Role, Runner};
use anyhow::{Context, Result, bail};
use image::RgbImage;
use std::path::Path;

pub(super) struct Router {
    model: Runner,
    scripts: Scripts,
}

/// What the classifier's labels mean for the readers of a catalog.
#[derive(Clone)]
struct Scripts {
    /// The reader of each label.
    routes: Vec<usize>,
    /// The label that stands for no script.
    blank: usize,
    /// The support that is enough to try each reader.
    hints: Vec<Option<f32>>,
}

#[derive(Clone)]
pub(super) struct Route {
    /// The reader for most of the line, and the one for another script it may hold.
    pub readers: [usize; 2],
    pub alternative_observed: bool,
    /// A reader that looks in addition, because the line or a neighbor hints at its script.
    pub hinted: Option<usize>,
    /// Readers of other scripts and how much of them the classifier saw, most first. They
    /// matter when the first reader leaves a part of the line out.
    pub traces: Vec<(usize, f32)>,
}

impl Router {
    /// Opens this many classifiers, which can all work at the same time.
    pub fn load(
        engine: &Engine,
        root: &Path,
        catalog: &Catalog,
        count: usize,
    ) -> Result<Vec<Self>> {
        let labels: Vec<String> =
            serde_json::from_slice(&std::fs::read(catalog::file(root, &catalog.labels)?)?)?;
        if labels.is_empty() || labels.len() > 256 {
            bail!("invalid script labels");
        }
        let blank = labels
            .iter()
            .position(|label| label == "Broken")
            .context("missing script blank label")?;
        let routes = labels
            .iter()
            .map(|label| {
                let script = label.strip_suffix("-dn").unwrap_or(label);
                let script = script.strip_suffix("_vert").unwrap_or(script);
                catalog
                    .readers
                    .iter()
                    .position(|reader| reader.scripts.iter().any(|s| s == script))
                    .unwrap_or(0)
            })
            .collect::<Vec<_>>();
        let scripts = Scripts {
            routes,
            blank,
            hints: catalog.readers.iter().map(|reader| reader.hint).collect(),
        };
        let model = catalog::file(root, &catalog.router)?;
        let blank_line = RgbImage::from_pixel(320, 48, image::Rgb([255, 255, 255]));
        let runners = engine.open(&model, Role::Classifier(count))?;
        runners
            .into_iter()
            .map(|model| {
                let mut router = Self {
                    model,
                    scripts: scripts.clone(),
                };
                router.select(&blank_line)?;
                Ok(router)
            })
            .collect()
    }

    pub fn select(&mut self, crop: &RgbImage) -> Result<Route> {
        let (width, input) = preprocess(crop)?;
        let input = Input {
            name: "image",
            shape: &[1, 1, 48, width],
            values: &input,
        };
        let scripts = &self.scripts;
        self.model.run(&[input], |outputs| {
            let (shape, scores) = outputs.scores(0)?;
            route(&shape, scores, scripts)
        })
    }
}

/// Picks the readers for a line from its script scores.
fn route(shape: &[i64], scores: &[f32], scripts: &Scripts) -> Result<Route> {
    let Scripts {
        routes,
        blank,
        hints,
    } = scripts;
    if shape.len() != 2 || shape[0] <= 0 || shape[1] != routes.len() as i64 {
        bail!("invalid script classifier output");
    }
    let mut counts = vec![0; routes.len()];
    let mut support = vec![0.0_f32; hints.len()];
    let mut previous = *blank;
    for row in scores.chunks_exact(routes.len()) {
        if row.iter().any(|p| !p.is_finite()) {
            bail!("nonfinite script classifier output");
        }
        for (&route, &probability) in routes.iter().zip(row) {
            if route != 0 {
                support[route] += probability;
            }
        }
        let index = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .context("empty script output")?
            .0;
        if index != *blank && index != previous {
            counts[index] += 1;
        }
        previous = index;
    }
    // Unknown/common labels retain the general reader. They never discard
    // a region or activate an open-ended recognizer search.
    let primary = counts
        .iter()
        .enumerate()
        .max_by_key(|&(i, count)| (*count, std::cmp::Reverse(i)))
        .map(|(index, _)| routes[index])
        .unwrap_or(0);
    let votes = |reader: usize| {
        let own = counts.iter().zip(routes).filter(|(_, r)| **r == reader);
        own.map(|(count, _)| *count).sum::<usize>()
    };
    let strongest = |fits: &dyn Fn(usize) -> bool| {
        (1..support.len())
            .filter(|&reader| fits(reader))
            .max_by(|&a, &b| support[a].total_cmp(&support[b]))
    };
    let beside_general = primary == 0 || hints[primary].is_some();
    let alternative =
        strongest(&|reader| beside_general && hints[reader].is_none() && support[reader] > 0.0);
    let alternative = alternative.unwrap_or(0);
    let hinted = strongest(&|reader| {
        reader != primary && hints[reader].is_some_and(|hint| support[reader] >= hint)
    });
    let others = (1..support.len()).filter(|&r| r != primary && hints[r].is_none());
    let mut traces = others.map(|r| (r, support[r])).collect::<Vec<_>>();
    traces.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(Route {
        readers: [primary, alternative],
        alternative_observed: votes(alternative) >= 2,
        hinted,
        traces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Labels: blank, Latin, a script whose reader follows hints, another script.
    fn routed(steps: &[[f32; 4]]) -> Route {
        let scripts = Scripts {
            routes: vec![0, 0, 1, 2],
            blank: 0,
            hints: vec![None, Some(0.1), None],
        };
        route(&[steps.len() as i64, 4], steps.as_flattened(), &scripts).unwrap()
    }

    #[test]
    fn a_hint_adds_a_reader_without_taking_the_place_of_the_alternative() {
        let latin = [0.05, 0.89, 0.0, 0.06];
        let hinting = [0.05, 0.80, 0.09, 0.06];
        let gap = [1.0, 0.0, 0.0, 0.0];
        let plain = routed(&[latin, gap, latin]);
        assert_eq!((plain.readers, plain.hinted), ([0, 2], None));
        let hinted = routed(&[hinting, gap, hinting]);
        assert_eq!((hinted.readers, hinted.hinted), ([0, 2], Some(1)));
        assert!(!hinted.alternative_observed);
    }

    #[test]
    fn a_line_in_the_hinted_script_starts_with_its_reader() {
        let own = [0.05, 0.05, 0.9, 0.0];
        let other = [0.0, 0.1, 0.0, 0.9];
        let gap = [1.0, 0.0, 0.0, 0.0];
        let line = routed(&[own, gap, own]);
        assert_eq!((line.readers, line.hinted), ([1, 0], None));
        let mixed = routed(&[own, gap, own, gap, own, other, gap, other]);
        assert_eq!((mixed.readers, mixed.hinted), ([1, 2], None));
        assert!(mixed.alternative_observed);
    }
}

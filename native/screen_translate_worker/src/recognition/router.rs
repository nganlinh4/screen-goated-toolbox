use super::catalog::{self, Catalog};
use super::router_preprocess::preprocess;
use crate::engine::{Engine, Input, Role, Runner};
use anyhow::{Context, Result, bail};
use image::RgbImage;
use std::path::Path;

pub(super) struct Router {
    model: Runner,
    routes: Vec<usize>,
    blank: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Route {
    pub readers: [usize; 2],
    pub alternative_observed: bool,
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
        let model = catalog::file(root, &catalog.router)?;
        let blank_line = RgbImage::from_pixel(320, 48, image::Rgb([255, 255, 255]));
        let runners = engine.open(&model, Role::Classifier(count))?;
        runners
            .into_iter()
            .map(|model| {
                let mut router = Self {
                    model,
                    routes: routes.clone(),
                    blank,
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
        let (routes, blank) = (&self.routes, self.blank);
        self.model.run(&[input], |outputs| {
            let (shape, scores) = outputs.scores(0)?;
            route(&shape, scores, routes, blank)
        })
    }
}

/// Picks the readers for a line from its script scores.
fn route(shape: &[i64], scores: &[f32], routes: &[usize], blank: usize) -> Result<Route> {
    if shape.len() != 2 || shape[0] <= 0 || shape[1] != routes.len() as i64 {
        bail!("invalid script classifier output");
    }
    let mut counts = vec![0; routes.len()];
    let mut support = vec![0.0_f32; routes.iter().max().copied().unwrap_or(0) + 1];
    let mut previous = blank;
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
        if index != blank && index != previous {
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
    let alternative = if primary != 0 {
        0
    } else {
        support
            .iter()
            .enumerate()
            .skip(1)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .filter(|(_, score)| **score > 0.0)
            .map(|(index, _)| index)
            .unwrap_or(0)
    };
    let alternative_votes = counts
        .iter()
        .zip(routes)
        .filter(|(_, route)| **route == alternative)
        .map(|(count, _)| *count)
        .sum::<usize>();
    Ok(Route {
        readers: [primary, alternative],
        alternative_observed: alternative_votes >= 2,
    })
}

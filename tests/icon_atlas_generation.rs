#[path = "../build_support/icon_atlas.rs"]
pub mod icon_atlas;
#[path = "../src/gui/icons/raster.rs"]
mod raster;

use resvg::{tiny_skia, usvg};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn source_path(root: &Path, file: &str) -> PathBuf {
    root.join("src/gui/icons/svg").join(file)
}

fn reference_alpha(path: &Path, pixels: u32) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let tree = usvg::Tree::from_data(
        &bytes,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(pixels, pixels).unwrap();
    let size = tree.size();
    let scale = pixels as f32 / size.width().max(size.height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|rgba| rgba[3])
        .collect()
}

#[test]
fn manifest_is_exhaustive_and_vector_pack_is_deterministic_and_compact() {
    let root = root();
    let manifest = icon_atlas::load_manifest(&root).unwrap();

    // Compare the build script's actual artifacts with an independent in-memory pass.
    let generated_rust = include_str!(concat!(env!("OUT_DIR"), "/icon_atlas_generated.rs"));
    let vectors = include_bytes!(concat!(env!("OUT_DIR"), "/icon-vectors.bin"));
    let packed = raster::decode_vector_pack(vectors, manifest.sprites.len());
    assert!(packed.iter().all(|sprite| !sprite.is_empty()));
    assert!(
        vectors.len() < 20_000,
        "compact icon vector pack budget regressed to {} bytes",
        vectors.len()
    );

    assert_eq!(generated_rust, icon_atlas::generate_rust(&manifest));
    assert_eq!(
        vectors.as_slice(),
        icon_atlas::encode_vectors(&root, &manifest).unwrap()
    );
}

#[test]
fn rasterized_vectors_match_reference_svg_renders_across_sizes() {
    let root = root();
    let manifest = icon_atlas::load_manifest(&root).unwrap();
    let deflated = icon_atlas::encode_vectors(&root, &manifest).unwrap();
    let sprites = raster::decode_vector_pack(&deflated, manifest.sprites.len());

    let mut worst_mean_error = 0.0_f64;
    let mut worst_case = String::new();
    for pixels in [12_u32, 16, 24, 33, 48, 67] {
        for (index, sprite) in manifest.sprites.iter().enumerate() {
            let expected = reference_alpha(&source_path(&root, &sprite.file), pixels);
            let actual = raster::rasterize_alpha(&sprites[index], pixels);
            assert_eq!(actual.len(), expected.len());
            assert!(
                actual.iter().any(|&v| v > 0),
                "{} at {pixels}px rasterized empty",
                sprite.file
            );
            let mean_error = expected
                .iter()
                .zip(&actual)
                .map(|(l, r)| (f64::from(*l) - f64::from(*r)).abs())
                .sum::<f64>()
                / expected.len() as f64
                / 255.0;
            if mean_error > worst_mean_error {
                worst_mean_error = mean_error;
                worst_case = format!("{} at {pixels}px", sprite.file);
            }
        }
    }
    // tiny-skia uses 4x4 supersampling (quantizing 1/3 and 2/3 edges to 64/192),
    // while our analytical scanline rasterizer computes exact 85/170 coverage.
    assert!(
        worst_mean_error < 0.035,
        "vector rasterizer mean alpha error regressed to {worst_mean_error:.4} at {worst_case}"
    );
}

#[test]
fn manifest_variants_are_unique() {
    let manifest = icon_atlas::load_manifest(&root()).unwrap();
    let mut seen = BTreeSet::new();
    for sprite in &manifest.sprites {
        for variant in &sprite.variants {
            assert!(seen.insert(variant), "duplicate icon variant {variant}");
        }
    }
}

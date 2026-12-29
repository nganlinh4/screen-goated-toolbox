use flate2::Compression;
use flate2::write::DeflateEncoder;
use resvg::usvg;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub const ATLAS_COLUMNS: u32 = 9;
pub const ATLAS_GUTTER: u32 = 2;

const COORD_SCALE: f32 = 30_000.0;
const OP_CLOSE: u8 = 0;
const OP_MOVE_TO: u8 = 1;
const OP_LINE_TO: u8 = 2;
const OP_QUAD_TO: u8 = 3;
const OP_CUBIC_TO: u8 = 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sprite {
    pub file: String,
    pub variants: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    pub sprites: Vec<Sprite>,
}

pub fn generate(manifest_dir: &Path, out_dir: &Path) {
    let manifest = load_manifest(manifest_dir).unwrap_or_else(|error| panic!("{error}"));
    let vectors = encode_vectors(manifest_dir, &manifest).unwrap_or_else(|error| panic!("{error}"));
    write_if_changed(&out_dir.join("icon-vectors.bin"), &vectors)
        .unwrap_or_else(|error| panic!("{error}"));
    let generated = generate_rust(&manifest);
    write_if_changed(
        &out_dir.join("icon_atlas_generated.rs"),
        generated.as_bytes(),
    )
    .unwrap_or_else(|error| panic!("{error}"));

    println!("cargo:rerun-if-changed=src/gui/icons/manifest.json");
    println!("cargo:rerun-if-changed=src/gui/icons/svg");
    for sprite in &manifest.sprites {
        println!("cargo:rerun-if-changed=src/gui/icons/svg/{}", sprite.file);
    }
}

pub fn load_manifest(manifest_dir: &Path) -> Result<Manifest, String> {
    let manifest_path = manifest_dir.join("src/gui/icons/manifest.json");
    let text = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("failed to read {}: {error}", manifest_path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("invalid {}: {error}", manifest_path.display()))?;
    let root = value
        .as_object()
        .ok_or_else(|| "icon manifest root must be an object".to_owned())?;
    if root.len() != 1 || !root.contains_key("sprites") {
        return Err("icon manifest root must contain only `sprites`".to_owned());
    }
    let entries = root["sprites"]
        .as_array()
        .ok_or_else(|| "icon manifest `sprites` must be an array".to_owned())?;
    let mut sprites = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let object = entry
            .as_object()
            .ok_or_else(|| format!("icon sprite {index} must be an object"))?;
        if object.len() != 2 || !object.contains_key("file") || !object.contains_key("variants") {
            return Err(format!(
                "icon sprite {index} must contain only `file` and `variants`"
            ));
        }
        let file = object["file"]
            .as_str()
            .ok_or_else(|| format!("icon sprite {index} has a non-string file"))?
            .to_owned();
        let variants = object["variants"]
            .as_array()
            .ok_or_else(|| format!("icon sprite {index} variants must be an array"))?
            .iter()
            .map(|variant| {
                variant
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("icon sprite {index} has a non-string variant"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        sprites.push(Sprite { file, variants });
    }
    validate_manifest(manifest_dir, &sprites)?;
    Ok(Manifest { sprites })
}

fn validate_manifest(manifest_dir: &Path, sprites: &[Sprite]) -> Result<(), String> {
    if sprites.is_empty() {
        return Err("icon manifest cannot be empty".to_owned());
    }
    let mut files = BTreeSet::new();
    let mut variants = BTreeSet::new();
    let mut previous = None;
    for sprite in sprites {
        if sprite.file.contains(['/', '\\']) || !sprite.file.ends_with(".svg") {
            return Err(format!(
                "icon source must be an SVG basename: {}",
                sprite.file
            ));
        }
        if previous.is_some_and(|name: &str| name >= sprite.file.as_str()) {
            return Err(
                "icon manifest sources must be unique and alphabetically sorted".to_owned(),
            );
        }
        previous = Some(&sprite.file);
        files.insert(sprite.file.clone());
        if sprite.variants.is_empty() {
            return Err(format!("icon source {} has no variants", sprite.file));
        }
        for variant in &sprite.variants {
            if !valid_rust_variant(variant) || !variants.insert(variant.clone()) {
                return Err(format!("invalid or duplicate icon variant: {variant}"));
            }
        }
    }

    let svg_dir = manifest_dir.join("src/gui/icons/svg");
    let disk_files = fs::read_dir(&svg_dir)
        .map_err(|error| format!("failed to read {}: {error}", svg_dir.display()))?
        .map(|entry| {
            entry
                .map_err(|error| error.to_string())?
                .file_name()
                .into_string()
                .map_err(|_| "icon source filename is not UTF-8".to_owned())
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    if files != disk_files {
        let missing = disk_files.difference(&files).cloned().collect::<Vec<_>>();
        let absent = files.difference(&disk_files).cloned().collect::<Vec<_>>();
        return Err(format!(
            "icon manifest/source mismatch; unmapped={missing:?}, absent={absent:?}"
        ));
    }
    Ok(())
}

fn valid_rust_variant(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_uppercase())
        && characters.all(|character| character.is_ascii_alphanumeric())
}

pub fn encode_vectors(manifest_dir: &Path, manifest: &Manifest) -> Result<Vec<u8>, String> {
    let count = u16::try_from(manifest.sprites.len())
        .map_err(|_| "too many icon sprites for u16 count".to_owned())?;
    let mut raw = Vec::new();
    raw.extend_from_slice(&count.to_le_bytes());

    for sprite in &manifest.sprites {
        let path = manifest_dir.join("src/gui/icons/svg").join(&sprite.file);
        let cmds = encode_svg_sprite(&path)?;
        let len = u16::try_from(cmds.len())
            .map_err(|_| format!("icon {} bytecode exceeds u16 length", path.display()))?;
        raw.extend_from_slice(&len.to_le_bytes());
        raw.extend_from_slice(&cmds);
    }

    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&raw)
        .map_err(|error| format!("failed to compress icon vectors: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("failed to finalize icon vector compression: {error}"))
}

fn encode_svg_sprite(path: &Path) -> Result<Vec<u8>, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    let tree = usvg::Tree::from_data(&bytes, &usvg::Options::default())
        .map_err(|error| format!("invalid icon SVG {}: {error}", path.display()))?;
    let size = tree.size();
    let norm = size.width().max(size.height());
    if norm <= 0.0 {
        return Err(format!("icon {} has empty viewBox", path.display()));
    }
    let mut cmds = Vec::new();
    collect_group_paths(path, tree.root(), 1.0 / norm, &mut cmds)?;
    if cmds.is_empty() {
        return Err(format!(
            "icon {} contains no drawable paths",
            path.display()
        ));
    }
    Ok(cmds)
}

fn collect_group_paths(
    source_path: &Path,
    group: &usvg::Group,
    inv_norm: f32,
    cmds: &mut Vec<u8>,
) -> Result<(), String> {
    if (group.opacity().get() - 1.0).abs() > 1e-4 {
        return Err(format!(
            "icon {} uses unsupported group opacity",
            source_path.display()
        ));
    }
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => collect_group_paths(source_path, child, inv_norm, cmds)?,
            usvg::Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                if path.stroke().is_some() {
                    return Err(format!(
                        "icon {} uses stroke; icons must be white fill masks",
                        source_path.display()
                    ));
                }
                let Some(fill) = path.fill() else {
                    continue;
                };
                if !matches!(fill.paint(), usvg::Paint::Color(color) if *color == usvg::Color::white())
                    || (fill.opacity().get() - 1.0).abs() > 1e-4
                    || fill.rule() != usvg::FillRule::NonZero
                {
                    return Err(format!(
                        "icon {} must render as an opaque white non-zero fill mask",
                        source_path.display()
                    ));
                }
                let transform = path.abs_transform();
                for segment in path.data().segments() {
                    match segment {
                        usvg::tiny_skia_path::PathSegment::MoveTo(mut p) => {
                            transform.map_point(&mut p);
                            cmds.push(OP_MOVE_TO);
                            push_point(cmds, p.x * inv_norm, p.y * inv_norm);
                        }
                        usvg::tiny_skia_path::PathSegment::LineTo(mut p) => {
                            transform.map_point(&mut p);
                            cmds.push(OP_LINE_TO);
                            push_point(cmds, p.x * inv_norm, p.y * inv_norm);
                        }
                        usvg::tiny_skia_path::PathSegment::QuadTo(mut c, mut p) => {
                            transform.map_point(&mut c);
                            transform.map_point(&mut p);
                            cmds.push(OP_QUAD_TO);
                            push_point(cmds, c.x * inv_norm, c.y * inv_norm);
                            push_point(cmds, p.x * inv_norm, p.y * inv_norm);
                        }
                        usvg::tiny_skia_path::PathSegment::CubicTo(mut c1, mut c2, mut p) => {
                            transform.map_point(&mut c1);
                            transform.map_point(&mut c2);
                            transform.map_point(&mut p);
                            cmds.push(OP_CUBIC_TO);
                            push_point(cmds, c1.x * inv_norm, c1.y * inv_norm);
                            push_point(cmds, c2.x * inv_norm, c2.y * inv_norm);
                            push_point(cmds, p.x * inv_norm, p.y * inv_norm);
                        }
                        usvg::tiny_skia_path::PathSegment::Close => {
                            cmds.push(OP_CLOSE);
                        }
                    }
                }
            }
            _ => {
                return Err(format!(
                    "icon {} contains non-path SVG node",
                    source_path.display()
                ));
            }
        }
    }
    Ok(())
}

fn push_point(cmds: &mut Vec<u8>, x: f32, y: f32) {
    let qx = (x * COORD_SCALE).round().clamp(-32767.0, 32767.0) as i16;
    let qy = (y * COORD_SCALE).round().clamp(-32767.0, 32767.0) as i16;
    cmds.extend_from_slice(&qx.to_le_bytes());
    cmds.extend_from_slice(&qy.to_le_bytes());
}

pub fn generate_rust(manifest: &Manifest) -> String {
    let mut output = String::from("// @generated by build_support/icon_atlas.rs\n");
    output.push_str(
        "impl Icon {\n    const fn sprite_index(self) -> usize {\n        match self {\n",
    );
    for (index, sprite) in manifest.sprites.iter().enumerate() {
        let pattern = sprite
            .variants
            .iter()
            .map(|variant| format!("Icon::{variant}"))
            .collect::<Vec<_>>()
            .join(" | ");
        writeln!(output, "            {pattern} => {index},").unwrap();
    }
    output.push_str("        }\n    }\n}\n");
    writeln!(
        output,
        "const ICON_SPRITE_COUNT: usize = {};\nconst ICON_ATLAS_COLUMNS: u32 = {ATLAS_COLUMNS};\nconst ICON_ATLAS_GUTTER: u32 = {ATLAS_GUTTER};\nconst ICON_VECTORS_DEFLATED: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/icon-vectors.bin\"));",
        manifest.sprites.len()
    )
    .unwrap();
    output.push_str("#[cfg(test)]\nconst ALL_ICONS: &[Icon] = &[\n");
    for sprite in &manifest.sprites {
        for variant in &sprite.variants {
            writeln!(output, "    Icon::{variant},").unwrap();
        }
    }
    output.push_str("];\n");
    output
}

fn write_if_changed(path: &PathBuf, bytes: &[u8]) -> Result<(), String> {
    if fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }
    fs::write(path, bytes).map_err(|error| format!("failed to write {}: {error}", path.display()))
}

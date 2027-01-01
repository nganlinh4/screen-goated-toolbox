#[path = "build_support/ai_worker_delivery.rs"]
mod ai_worker_delivery;
#[path = "build_support/compressed_assets.rs"]
mod compressed_assets;
#[path = "build_support/creation_delivery.rs"]
mod creation_delivery;
#[path = "build_support/delivery_channel.rs"]
mod delivery_channel;
#[path = "build_support/external_tool_delivery.rs"]
mod external_tool_delivery;
#[path = "build_support/help_index_delivery.rs"]
mod help_index_delivery;
#[path = "build_support/icon_atlas.rs"]
mod icon_atlas;
#[path = "build_support/local_asr_delivery.rs"]
mod local_asr_delivery;
#[path = "build_support/model_catalog.rs"]
mod model_catalog;
#[path = "build_support/recorder_delivery.rs"]
mod recorder_delivery;
#[path = "build_support/ui_assets_delivery.rs"]
mod ui_assets_delivery;
#[path = "build_support/vc_runtime_delivery.rs"]
mod vc_runtime_delivery;
#[path = "build_support/visual_grounder_delivery.rs"]
mod visual_grounder_delivery;

#[path = "build_support/web_asset_delivery.rs"]
mod web_asset_delivery;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder as _};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let model_manifest_path = selected_model_catalog(&manifest_dir);

    // Declare the custom configuration 'nopack' to avoid warnings
    println!("cargo::rustc-check-cfg=cfg(nopack)");
    delivery_channel::configure_build();

    model_catalog::generate(
        &model_manifest_path,
        &out_dir.join("model_catalog_generated.rs"),
        model_catalog::GENERATOR_SCHEMA,
    );
    ai_worker_delivery::generate(&manifest_dir, &out_dir);
    compressed_assets::generate(&manifest_dir, &out_dir);
    creation_delivery::generate(&manifest_dir, &out_dir);
    help_index_delivery::generate(&manifest_dir, &out_dir);
    icon_atlas::generate(&manifest_dir, &out_dir);
    external_tool_delivery::generate(&manifest_dir, &out_dir);
    local_asr_delivery::generate(&manifest_dir, &out_dir);
    recorder_delivery::generate(&manifest_dir, &out_dir);
    ui_assets_delivery::generate(&manifest_dir, &out_dir);
    web_asset_delivery::generate(&manifest_dir, &out_dir);
    vc_runtime_delivery::generate(&manifest_dir, &out_dir);
    visual_grounder_delivery::generate(&manifest_dir, &out_dir);

    let assets_dir = manifest_dir.join("assets");

    // Generate the Windows app icon and compact 128px UI icons into OUT_DIR.
    let app_icon_small_path = assets_dir.join("app-icon-small.png");
    let app_icon_light_path = assets_dir.join("app-icon-small-light.png");
    let generated_ico_path = out_dir.join("app.ico");
    if app_icon_small_path.exists() {
        create_multi_size_ico(&app_icon_small_path, &generated_ico_path);
        create_ui_app_icon(&app_icon_small_path, &out_dir.join("app-icon-ui-dark.png"));
    }
    if app_icon_light_path.exists() {
        create_ui_app_icon(&app_icon_light_path, &out_dir.join("app-icon-ui-light.png"));
    }

    // Embed icon and version resources in Windows executables.
    #[cfg(target_os = "windows")]
    {
        let rc_path = manifest_dir.join("app.rc");

        if generated_ico_path.exists() && rc_path.exists() {
            let generated_rc_path = out_dir.join("app.rc");
            write_generated_rc(&rc_path, &generated_rc_path, &generated_ico_path);

            let mut res = winres::WindowsResource::new();
            res.set_output_directory(&out_dir.display().to_string());
            res.set_resource_file(&generated_rc_path.display().to_string());

            if let Err(err) = res.compile() {
                panic!("Failed to compile Windows resources: {err}");
            }
        }
    }

    restrict_static_imports_to_system32();

    println!("cargo:rerun-if-changed=assets/app-icon-small.png");
    println!("cargo:rerun-if-changed=assets/app-icon-small-light.png");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_support/compressed_assets.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_constants.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_realtime.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_retry.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_validation.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_validation/endpoints.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_validation/presentation.rs");
    println!("cargo:rerun-if-changed=build_support/model_catalog_validation/vision.rs");
    println!("cargo:rerun-if-changed=build_support/creation_delivery.rs");
    println!("cargo:rerun-if-changed=build_support/delivery_channel.rs");
    println!("cargo:rerun-if-changed=build_support/icon_atlas.rs");
    println!("cargo:rerun-if-changed=build_support/external_tool_delivery.rs");
    println!("cargo:rerun-if-changed=build_support/local_asr_delivery.rs");
    println!("cargo:rerun-if-changed=build_support/recorder_delivery.rs");
    println!("cargo:rerun-if-changed=build_support/ai_worker_delivery.rs");
    println!("cargo:rerun-if-changed=native/live_music_protocol/src/lib.rs");
    println!("cargo:rerun-if-changed=native/live_music_worker/package-inputs.json");
    println!("cargo:rerun-if-changed=native/screen_translate_worker/package-inputs.json");
    println!("cargo:rerun-if-changed=src/component_registry/screen_text_detector/protocol.rs");
    println!("cargo:rerun-if-changed=build_support/ui_assets_delivery.rs");
    println!("cargo:rerun-if-changed=build_support/vc_runtime_delivery.rs");
    println!("cargo:rerun-if-changed=build_support/visual_grounder_delivery.rs");
    println!("cargo:rerun-if-changed={}", model_manifest_path.display());
}

/// Benchmark day compiles provisional endpoints from a superset catalog outside
/// the repository, so the tracked catalog is never swapped under a build. Only
/// debug builds accept it: a release can never ship provisional rows.
fn selected_model_catalog(manifest_dir: &Path) -> PathBuf {
    const CANDIDATE_CATALOG: &str = "SGT_CATALOG_BENCH_MANIFEST";
    println!("cargo:rerun-if-env-changed={CANDIDATE_CATALOG}");
    let Some(candidate) = std::env::var_os(CANDIDATE_CATALOG).filter(|path| !path.is_empty())
    else {
        return manifest_dir.join("catalog/model_catalog.json");
    };
    assert_eq!(
        std::env::var("PROFILE").as_deref(),
        Ok("debug"),
        "{CANDIDATE_CATALOG} is allowed only for debug-profile benchmark builds"
    );
    let candidate = PathBuf::from(candidate);
    assert!(
        candidate.is_absolute(),
        "{CANDIDATE_CATALOG} must be an absolute path"
    );
    candidate
}

/// The portable exe often runs from a shared folder such as Downloads, where a
/// same-named uxtheme.dll or dwmapi.dll beside it would otherwise be loaded at
/// process start. Every static import is a Windows system DLL and the CRT is
/// static, so resolving them only from System32 (LOAD_LIBRARY_SEARCH_SYSTEM32)
/// loses nothing. Components loaded later with LoadLibrary are unaffected.
fn restrict_static_imports_to_system32() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        if std::env::var("PROFILE").as_deref() != Ok("debug") {
            println!("cargo:rustc-link-arg-bins=/OPT:REF,ICF");
        }
    }
}

#[cfg(target_os = "windows")]
fn write_generated_rc(template_path: &Path, rc_path: &Path, ico_path: &Path) {
    let template = fs::read_to_string(template_path)
        .unwrap_or_else(|err| panic!("Failed to read {}: {}", template_path.display(), err));
    let ico_path = ico_path.to_string_lossy().replace('\\', "/");
    let generated = template.replace("\"assets/app.ico\"", &format!("\"{ico_path}\""));
    fs::write(rc_path, generated)
        .unwrap_or_else(|err| panic!("Failed to write {}: {}", rc_path.display(), err));
}

fn create_multi_size_ico(png_path: &Path, ico_path: &Path) {
    let img = match image::open(png_path) {
        Ok(i) => i,
        Err(e) => {
            println!("cargo:warning=Failed to open PNG for ICO creation: {}", e);
            return;
        }
    };
    let mut file = match fs::File::create(ico_path) {
        Ok(f) => f,
        Err(e) => {
            println!("cargo:warning=Failed to create ICO file: {}", e);
            return;
        }
    };

    // Reduced sizes to save space: 16, 32, 48, 256 (Removed 64)
    let sizes = [16, 32, 48, 256];
    let num_images = sizes.len() as u16;

    // ICO Header
    file.write_all(&[0, 0]).unwrap(); // Reserved
    file.write_all(&[1, 0]).unwrap(); // Type 1 (Icon)
    file.write_all(&num_images.to_le_bytes()).unwrap();

    let mut offset = 6 + (16 * num_images as u32);

    // Prepare image data
    let mut images_data: Vec<Vec<u8>> = Vec::new();

    for &size in &sizes {
        let mut data = Vec::new();

        if size >= 48 {
            // PNG-in-ICO (supported natively since Windows Vista) with clean
            // transparent RGB and maximum zlib compression.
            let resized = img
                .resize(size, size, image::imageops::FilterType::Lanczos3)
                .to_rgba8();
            data = encode_clean_rgba_png(&resized);
        } else {
            // BMP format for smaller sizes
            let resized = img.resize(size, size, image::imageops::FilterType::Lanczos3);
            let rgba = resized.to_rgba8();

            // BMP Header (40 bytes)
            data.extend_from_slice(&40u32.to_le_bytes());
            data.extend_from_slice(&(size as i32).to_le_bytes());
            data.extend_from_slice(&(size as i32 * 2).to_le_bytes()); // Height * 2
            data.extend_from_slice(&[1, 0]); // Planes
            data.extend_from_slice(&[32, 0]); // BPP
            data.extend_from_slice(&[0, 0, 0, 0]); // Compression
            data.extend_from_slice(&[0, 0, 0, 0]); // ImageSize
            data.extend_from_slice(&[0, 0, 0, 0]); // Xppm
            data.extend_from_slice(&[0, 0, 0, 0]); // Yppm
            data.extend_from_slice(&[0, 0, 0, 0]); // ColorsUsed
            data.extend_from_slice(&[0, 0, 0, 0]); // ColorsImportant

            // Pixel Data (BGRA, bottom-up)
            for row in (0..rgba.height()).rev() {
                for col in 0..rgba.width() {
                    let pixel = rgba.get_pixel(col, row);
                    data.push(pixel[2]); // B
                    data.push(pixel[1]); // G
                    data.push(pixel[0]); // R
                    data.push(pixel[3]); // A
                }
            }

            // AND Mask (1 bit per pixel, padded to 32 bits)
            // All zeros (transparent) since we use alpha channel
            let row_bytes = size.div_ceil(32) * 4;
            data.extend(std::iter::repeat_n(0, (size * row_bytes) as usize));
        }
        images_data.push(data);
    }

    // Write Directory Entries
    for (i, size) in sizes.iter().enumerate() {
        let width = if *size == 256 { 0 } else { *size as u8 };
        let height = if *size == 256 { 0 } else { *size as u8 };
        let data_size = images_data[i].len() as u32;

        file.write_all(&[width]).unwrap();
        file.write_all(&[height]).unwrap();
        file.write_all(&[0]).unwrap(); // Colors
        file.write_all(&[0]).unwrap(); // Reserved
        file.write_all(&[1, 0]).unwrap(); // Planes
        file.write_all(&[32, 0]).unwrap(); // BPP
        file.write_all(&data_size.to_le_bytes()).unwrap();
        file.write_all(&offset.to_le_bytes()).unwrap();

        offset += data_size;
    }

    // Write Image Data
    for data in images_data {
        file.write_all(&data).unwrap();
    }
}

fn create_ui_app_icon(png_path: &Path, out_path: &Path) {
    let img = image::open(png_path)
        .unwrap_or_else(|e| panic!("Failed to open {}: {e}", png_path.display()));
    let resized = img
        .resize(128, 128, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let png = encode_clean_rgba_png(&resized);
    if fs::read(out_path).is_ok_and(|existing| existing == png) {
        return;
    }
    fs::write(out_path, png)
        .unwrap_or_else(|e| panic!("Failed to write {}: {e}", out_path.display()));
}

fn encode_clean_rgba_png(rgba: &image::RgbaImage) -> Vec<u8> {
    let mut cleaned = rgba.as_raw().to_vec();
    for px in cleaned.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        }
    }
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            &cleaned,
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .expect("encode optimized PNG icon");
    out
}

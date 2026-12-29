use super::*;
use crate::component_registry::persisted_download;
use crate::component_registry::resumable_download::{BodyValidators, OpenedBody};
use sha2::{Digest as _, Sha256};
use std::io::Write as _;

const CONTENT: &[u8] = b"grounder weights";
const DAMAGED: &[u8] = b"grounder w3ights";

fn digest(bytes: &[u8]) -> &'static str {
    Box::leak(format!("{:x}", Sha256::digest(bytes)).into_boxed_str())
}

fn synthetic_package(id: &'static str) -> (&'static GrounderPackage, Vec<u8>) {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file(
            "models/weights.bin",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    writer.write_all(CONTENT).unwrap();
    let archive = writer.finish().unwrap().into_inner();
    let files = Box::leak(Box::new([GrounderFile {
        path: "models/weights.bin",
        size_bytes: CONTENT.len() as u64,
        sha256: digest(CONTENT),
    }]));
    let pkg = Box::leak(Box::new(GrounderPackage {
        id,
        version: "1.0.0",
        asset: "weights.zip",
        download_url: "https://example.invalid/weights.zip",
        size_bytes: archive.len() as u64,
        sha256: digest(&archive),
        unpacked_size_bytes: CONTENT.len() as u64,
        files,
    }));
    (pkg, archive)
}

/// Leaves the complete archive where a finished transfer puts it.
fn receive(pkg: &GrounderPackage, archive: &[u8]) -> PathBuf {
    let part = persisted_download::part_path(pkg.id, pkg.sha256).unwrap();
    let archive = archive.to_vec();
    persisted_download::download_with(
        &part,
        pkg.download_url,
        pkg.size_bytes,
        pkg.sha256,
        &AtomicBool::new(false),
        &|_| {},
        &mut |offset, _| {
            Ok(OpenedBody {
                reader: Box::new(std::io::Cursor::new(archive[offset as usize..].to_vec())),
                offset,
                validators: BodyValidators::default(),
            })
        },
        &|_| true,
    )
    .unwrap();
    part
}

fn install(pkg: &'static GrounderPackage) {
    install::ensure(pkg, false, &AtomicBool::new(false), |_, _| {}).unwrap();
}

#[test]
fn a_damaged_file_of_unchanged_size_is_replaced_and_no_archive_stays() {
    let (pkg, archive) = synthetic_package("test-grounder-repair");
    let part = receive(pkg, &archive);
    install(pkg);
    assert!(validate_install(pkg).is_ok());
    assert!(!part.exists());

    let installed = version_root(pkg).unwrap().join("models/weights.bin");
    std::fs::write(&installed, DAMAGED).unwrap();
    assert!(validate_status(pkg).is_ok(), "sizes alone look right");
    assert!(validate_install(pkg).is_err());

    receive(pkg, &archive);
    install(pkg);
    assert_eq!(std::fs::read(&installed).unwrap(), CONTENT);
    assert!(lock_component_files(&version_root(pkg).unwrap(), pkg.files).is_ok());
    assert!(!part.exists());

    // An archive received beside a healthy install is not kept either.
    receive(pkg, &archive);
    install(pkg);
    assert!(!part.exists());
}

#[test]
fn receipts_and_the_component_catalog_name_the_same_dependencies() {
    let (rt, model) = deliveries().expect("tracked visual grounder delivery");
    assert_eq!(receipt(rt).dependencies, ["vc14-x64-runtime"]);
    for pkg in [rt, model] {
        let listed = crate::component_registry::embedded_catalog()
            .components
            .iter()
            .find(|component| component.id == pkg.id)
            .unwrap();
        assert_eq!(listed.dependencies, receipt(pkg).dependencies);
    }
}

#[test]
fn the_title_states_the_contract_size_in_every_language() {
    let (rt, model) = deliveries().expect("tracked visual grounder delivery");
    let bytes = rt.size_bytes + model.size_bytes;
    let size = crate::gui::locale::storage::format_size(bytes);
    for language in ["en", "ko", "vi"] {
        let text = LocaleText::get(language);
        let name = text.auxiliary.managed_tools.tool_visual_grounder;
        let title = title_with_size(&text, bytes);
        assert!(title.starts_with(name), "{language}: {title}");
        assert!(title.contains(&size), "{language}: {title}");
        assert_eq!(
            title_with_size(&text, 1_250_000_000),
            format!("{name} (1.3 GB)")
        );
        assert!(!title.contains(['{', '}']), "{language}: {title}");
        assert_eq!(title_with_size(&text, 0), name);
    }
}

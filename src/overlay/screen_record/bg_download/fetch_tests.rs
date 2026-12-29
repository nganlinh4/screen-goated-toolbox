use super::*;
use std::path::PathBuf;

fn fixture_dir(label: &str) -> PathBuf {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let dir = crate::paths::test_scratch_dir().join(format!(
        "sgt-bg-fetch-{label}-{}-{}",
        std::process::id(),
        u64::from_ne_bytes(random)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbImage::new(width, height)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

fn downloaded(dir: &Path, bytes: &[u8]) -> OwnedFile {
    create_owned(&dir.join(".download-fixture.part"), bytes).unwrap()
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).unwrap().next().is_none()
}

#[test]
fn a_cancelled_download_leaves_no_temporary_file() {
    let dir = fixture_dir("cancelled");
    let cancelled = AtomicBool::new(true);
    let file = downloaded(&dir, &png(4, 4));
    assert!(prepare_and_publish("warm-abstract", file, "png", &cancelled).is_err());
    assert!(is_empty(&dir));
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn a_rejected_image_leaves_no_temporary_file() {
    let dir = fixture_dir("rejected");
    let file = downloaded(&dir, b"not an image at all");
    assert!(normalize_downloaded_image_for_export(file, "png").is_err());
    assert!(is_empty(&dir));
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn normalization_owns_its_output_and_removes_the_superseded_download() {
    let dir = fixture_dir("normalized");
    let small = downloaded(&dir, &png(4, 4));
    let (kept, ext) = normalize_downloaded_image_for_export(small, "png").unwrap();
    assert_eq!(ext, "png");
    drop(kept);
    assert!(is_empty(&dir), "an unpublished download is removed");

    let large = downloaded(&dir, &png(MAX_DIM + 1, 2));
    let (normalized, ext) = normalize_downloaded_image_for_export(large, "png").unwrap();
    assert_eq!(ext, "jpg");
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [".download-fixture.normalized.part"]);
    drop(normalized);
    assert!(is_empty(&dir), "an unpublished re-encode is removed");
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn creation_never_replaces_or_claims_an_existing_file() {
    let dir = fixture_dir("existing");
    let path = dir.join("upload.png");
    std::fs::write(&path, b"earlier").unwrap();
    let error = create_owned(&path, b"later").err().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&path).unwrap(), b"earlier");
    std::fs::remove_dir_all(dir).unwrap();
}

use super::*;

fn key_file(label: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    crate::paths::test_scratch_dir().join(format!(
        "sgt-recovery-key-{label}-{}-{unique}.bin",
        std::process::id()
    ))
}

fn unsealed_by_dpapi(path: &Path) -> [u8; KEY_BYTES] {
    let body = std::fs::read(path).unwrap();
    let sealed = body
        .strip_prefix(SEALED_MAGIC)
        .expect("the key file is sealed");
    unseal(sealed).unwrap().try_into().unwrap()
}

#[test]
fn tags_survive_a_reloaded_key_and_reject_changed_or_missing_tags() {
    let tag_value = sign(b"record").unwrap();
    forget_cached_key();
    assert!(verify(b"record", Some(&tag_value)));
    assert!(!verify(b"recorD", Some(&tag_value)));
    assert!(!verify(b"record", None));
    assert!(!verify(b"record", Some(&"0".repeat(64))));
}

#[test]
fn a_new_key_is_stored_sealed_for_this_user() {
    let path = key_file("new");
    let key = load_or_create(&path).unwrap();
    let body = std::fs::read(&path).unwrap();
    assert!(body.starts_with(SEALED_MAGIC));
    assert!(!body.windows(KEY_BYTES).any(|window| window == key));
    assert_eq!(unsealed_by_dpapi(&path), key);
    assert_eq!(load_or_create(&path).unwrap(), key);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn an_unsealed_key_from_an_earlier_build_is_sealed_in_place() {
    let path = key_file("legacy");
    let legacy = [7_u8; KEY_BYTES];
    std::fs::write(&path, legacy).unwrap();
    let tag_value = tag(&legacy, b"record");

    assert_eq!(load_or_create(&path).unwrap(), legacy);
    assert_eq!(unsealed_by_dpapi(&path), legacy);
    // Records the earlier build tagged keep their proof after migration.
    let reloaded = load_or_create(&path).unwrap();
    assert_eq!(tag(&reloaded, b"record"), tag_value);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_key_that_cannot_be_unsealed_is_replaced_and_its_tags_stay_unproven() {
    let old = [9_u8; KEY_BYTES];
    let old_tag = tag(&old, b"record");
    // Sealed for another purpose (as a blob from another user or machine
    // fails), damaged, and of an unknown format.
    let foreign = [
        SEALED_MAGIC,
        crate::crypto::dpapi::seal(&old, b"another purpose")
            .unwrap()
            .as_slice(),
    ]
    .concat();
    for stored in [
        foreign,
        [SEALED_MAGIC, b"damaged".as_slice()].concat(),
        b"not a key".to_vec(),
    ] {
        let path = key_file("unsealable");
        std::fs::write(&path, &stored).unwrap();
        let replacement = load_or_create(&path).unwrap();
        assert_ne!(replacement, old);
        assert_ne!(tag(&replacement, b"record"), old_tag);
        assert_eq!(unsealed_by_dpapi(&path), replacement);
        assert_eq!(load_or_create(&path).unwrap(), replacement);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_key_file_that_cannot_be_opened_fails_closed_and_is_kept() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let path = key_file("locked");
    let key = load_or_create(&path).unwrap();
    let stored = std::fs::read(&path).unwrap();
    let exclusive = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(load_or_create(&path).is_err());
    drop(exclusive);
    assert_eq!(std::fs::read(&path).unwrap(), stored);
    assert_eq!(load_or_create(&path).unwrap(), key);
    std::fs::remove_file(path).unwrap();
}

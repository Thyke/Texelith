use super::*;

#[test]
fn a_manifest_created_after_preflight_cannot_be_replaced() {
    let root_fixture = crate::test_support::unique_temp_dir("publication-race");
    let root = root_fixture.path().to_path_buf();
    let destination = root.join("job.json");
    let staged = root.join("staged.json");
    tx::preflight(&root, &["job.json"]).unwrap();
    std::fs::write(&staged, b"new complete record").unwrap();
    std::fs::write(&destination, b"concurrently created unrelated record").unwrap();
    assert!(install_manifest(&staged, &destination).is_err());
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        b"concurrently created unrelated record"
    );
    assert_eq!(std::fs::read(&staged).unwrap(), b"new complete record");
}

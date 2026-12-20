use xhs_search_rs::config::{resolve_home, resolve_paths};

#[test]
fn xhs_home_wins() {
    assert_eq!(resolve_home(Some("/tmp/x")), std::path::PathBuf::from("/tmp/x"));
}

#[test]
fn xhs_home_defaults_to_dot_dir() {
    assert!(resolve_home(None).ends_with(".xhs-search"));
}

#[test]
fn paths_derive_from_root() {
    let p = resolve_paths(Some("/tmp/x"));
    assert_eq!(
        p.cookie,
        std::path::PathBuf::from("/tmp/x").join("bin").join("cookies.json")
    );
    assert_eq!(p.spider, std::path::PathBuf::from("/tmp/x").join("spider"));
}

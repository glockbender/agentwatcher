//! The one comparison the app and the IDE plugin both rely on: Swift's `ReleaseVersionTests`
//! under the same names.

use agent_watch_core::release_version::is_newer;

/// `0.1.10` is later than `0.1.9`, and no comparison of strings will say so.
#[test]
fn versions_compare_by_number_where_they_are_numbers() {
    assert!(is_newer("0.1.10", "0.1.9"));
    assert!(!is_newer("0.1.9", "0.1.10"));
    assert!(!is_newer("0.1.3", "0.1.3"));
    assert!(is_newer("1.0", "0.9.9"));
}

/// A finished build is later than its own pre-release, and two pre-releases of one build
/// compare by their tag.
#[test]
fn a_finished_build_is_later_than_its_pre_release() {
    assert!(is_newer("0.3.0", "0.3.0-beta"));
    assert!(!is_newer("0.2.0-rc1", "0.2.0"));
    assert!(is_newer("0.2.0-rc2", "0.2.0-rc1"));
    assert!(is_newer("0.2.0-rc1", "0.1.9"));
}

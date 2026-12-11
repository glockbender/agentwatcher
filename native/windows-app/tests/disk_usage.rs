//! The disk walk on real folders of the test's own: hard links, junctions, `.git` and folders Git
//! lists separately.
#![cfg(windows)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use agent_watch_core::working_copies::WorktreeScanFailure;
use agent_watch_windows::disk_usage::{measured_bytes, plain_canonical};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A megabyte: far more than any folder's own entry, so a count that includes it shows.
const LARGE: usize = 1 << 20;

/// A folder of the test's own, removed with it unless the test failed. A junction in it is
/// removed as a link: its target is not entered.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn scratch() -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "AgentWatchDiskUsageTests.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Scratch(plain_canonical(&root).unwrap())
}

fn measure(folder: &Path, boundaries: &[PathBuf]) -> Result<i64, WorktreeScanFailure> {
    let boundaries: BTreeSet<PathBuf> = boundaries.iter().cloned().collect();
    measured_bytes(
        folder,
        &boundaries,
        Instant::now() + Duration::from_secs(30),
    )
}

/// A junction made with `mklink /J`, which needs no privilege.
fn junction(link: &Path, target: &Path) {
    let status = Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("cmd runs")
        .status;
    assert!(status.success());
}

/// A file's bytes are counted at least whole, and a second name for it adds nothing.
#[test]
fn a_file_with_two_names_is_counted_once() {
    let folder = scratch();
    let tree = folder.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join("one"), vec![1_u8; LARGE]).unwrap();
    let once = measure(&tree, &[]).unwrap();
    assert!(once >= i64::try_from(LARGE).unwrap(), "{once}");
    std::fs::hard_link(tree.join("one"), tree.join("two")).unwrap();
    let twice = measure(&tree, &[]).unwrap();
    assert!(twice - once < 65_536, "{once} then {twice}");
}

/// A junction to a large folder outside adds next to nothing: its target is not walked. A
/// measured folder that is itself a junction cannot be measured.
#[test]
fn a_junction_is_not_followed() {
    let folder = scratch();
    let (tree, outside) = (folder.join("tree"), folder.join("outside"));
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("large"), vec![1_u8; LARGE]).unwrap();
    std::fs::write(tree.join("small"), b"small").unwrap();
    let before = measure(&tree, &[]).unwrap();
    junction(&tree.join("target"), &outside);
    let after = measure(&tree, &[]).unwrap();
    assert!(after - before < 65_536, "{before} then {after}");
    let linked = folder.join("linked");
    junction(&linked, &outside);
    assert_eq!(measure(&linked, &[]), Err(WorktreeScanFailure::Size));
    assert!(measure(&outside, &[]).unwrap() >= i64::try_from(LARGE).unwrap());
}

/// `.git` at any depth and a folder Git lists separately are left out.
#[test]
fn git_folders_and_listed_copies_are_left_out() {
    let folder = scratch();
    let tree = folder.join("tree");
    std::fs::create_dir_all(tree.join("src")).unwrap();
    std::fs::write(tree.join("src").join("a"), b"a").unwrap();
    let base = measure(&tree, &[]).unwrap();
    std::fs::create_dir_all(tree.join(".git")).unwrap();
    std::fs::write(tree.join(".git").join("pack"), vec![1_u8; LARGE]).unwrap();
    std::fs::create_dir_all(tree.join("sub")).unwrap();
    std::fs::write(tree.join("sub").join(".git"), vec![1_u8; LARGE]).unwrap();
    let nested = tree.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("copy"), vec![1_u8; LARGE]).unwrap();
    let without = measure(&tree, std::slice::from_ref(&nested)).unwrap();
    assert!(without - base < 65_536, "{base} then {without}");
    let with = measure(&tree, &[]).unwrap();
    assert!(
        with - without >= i64::try_from(LARGE).unwrap(),
        "{without} then {with}"
    );
}

/// How long a real folder takes: the folder is named by `AGENT_WATCH_MEASURE_FOLDER`. Run by hand
/// with `cargo test --test disk_usage -- --ignored --nocapture`.
#[test]
#[ignore = "measures a folder named by the person running it"]
fn the_time_a_named_folder_takes() {
    let folder = plain_canonical(Path::new(
        &std::env::var_os("AGENT_WATCH_MEASURE_FOLDER").expect("a folder to measure"),
    ))
    .unwrap();
    let started = Instant::now();
    let bytes = measured_bytes(
        &folder,
        &BTreeSet::new(),
        Instant::now() + Duration::from_secs(60),
    );
    eprintln!("{bytes:?} in {:?}", started.elapsed());
}

/// A missing folder and a file are not folders to measure; a deadline already past ends the
/// walk with a timeout.
#[test]
fn what_is_not_a_folder_or_out_of_time_has_no_size() {
    let folder = scratch();
    std::fs::write(folder.join("file"), b"x").unwrap();
    assert_eq!(
        measure(&folder.join("missing"), &[]),
        Err(WorktreeScanFailure::Size)
    );
    assert_eq!(
        measure(&folder.join("file"), &[]),
        Err(WorktreeScanFailure::Size)
    );
    let past = measured_bytes(&folder, &BTreeSet::new(), Instant::now());
    assert_eq!(past, Err(WorktreeScanFailure::Timeout));
}

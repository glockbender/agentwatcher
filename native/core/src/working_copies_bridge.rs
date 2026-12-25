//! What the Mac app asks about a repository's working copies (ADR-0032). The rules are
//! `working_copies`' and the page's words `working_copies_page`'s; this module only spells them
//! for the app, which runs Git and measures the disk.
//!
//! What Git printed comes as bytes: a path may hold a newline, and a name in the index need not
//! be text. A path comes as its components, root first, after the app resolved its links.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::working_copies::{
    BUILD_FOLDER_NAMES, BuildFolderFinding, BuildFolderStanding, CACHE_TAG_NAME,
    CACHE_TAG_SIGNATURE, OPERATION_MARKERS, RemoteHistory, WorktreeChanges, WorktreeConcern,
    WorktreeInspection, WorktreeOwner, WorktreeRecord, WorktreeScanFailure, assess_worktree,
    index_shows_every_path, lies_in, project_folder, report_build_folder, report_order,
    status_arguments, status_changes, worktree_list,
};
use crate::working_copies_page::{
    BY_SIZE, CHOOSE_FOLDER, COPY_PATH, LOCAL_WORK, MEASURED, MEASURED_NOTE, NO_FOLDERS, OWNER,
    REPOSITORY, SCAN, SCANNING, eligible_text, entry_title, local_work_text, owner_text, size_text,
    trash_question,
};

/// Bytes Git printed, and what is asked of them.
#[derive(Deserialize)]
#[serde(tag = "file", rename_all = "camelCase")]
pub(crate) enum Reading {
    /// The records of `git worktree list --porcelain -z`, or `null` for another output.
    WorktreeList,
    /// Whether the index, as `git ls-files -v --stage -z` prints it, hides no path from status.
    IndexShowsEveryPath,
    /// How to ask for the copy's status, from the names of its content filters; `null` when a
    /// name is not text.
    StatusArguments,
    /// The changes in what that status printed, or `null` for another output.
    StatusChanges,
}

pub(crate) fn read(reading: &Reading, bytes: &[u8]) -> Value {
    match reading {
        Reading::WorktreeList => json!(
            worktree_list(bytes, |path| path.starts_with('/'))
                .map(|records| records.into_iter().map(Record::from).collect::<Vec<_>>())
        ),
        Reading::IndexShowsEveryPath => json!(index_shows_every_path(bytes)),
        Reading::StatusArguments => json!(status_arguments(bytes, "/dev/null")),
        Reading::StatusChanges => json!(status_changes(bytes).map(LocalWork::from)),
    }
}

#[derive(Deserialize)]
#[serde(tag = "rule", rename_all = "camelCase")]
pub(crate) enum Rule {
    /// What the app looks for on disk: the build folders' names, the marker files in a copy's Git
    /// folder and the tag of a cache.
    Names,
    /// Everything the page says that is not about one copy.
    PageWords,
    /// What the page says about each listed copy, and the size of every measured build folder.
    PageLines { copies: Vec<PageCopy> },
    /// What the report says about a copy. `inspection` is `null` for a bare one, which has
    /// nothing to look at.
    Assess {
        record: Record,
        #[serde(default)]
        inspection: Option<Inspection>,
    },
    /// How Git regards a build folder, or `null` when its answers are not ones.
    #[serde(rename_all = "camelCase")]
    BuildFolderStanding {
        listing_status: i32,
        lists_files: bool,
        ignore_status: i32,
    },
    /// What the report says about a build folder.
    #[serde(rename_all = "camelCase")]
    BuildFolder {
        finding: Finding,
        may_offer_cleanup: bool,
    },
    /// What the locally recorded remote branches say about the copy's commit. `branch` is what
    /// Git printed, `null` when it could not be asked.
    RemoteHistory {
        #[serde(default)]
        branch: Option<String>,
    },
    /// The places of `items` in the order the report lists them.
    ReportOrder { items: Vec<Sized> },
    /// Why a repository could not be looked at.
    ScanFailure { failure: Failure },
    /// The folder of the project a shared Git folder belongs to.
    #[serde(rename_all = "camelCase")]
    ProjectFolder { common_directory: Vec<String> },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Record {
    path: String,
    branch: Option<String>,
    bare: bool,
    locked: bool,
    prunable: bool,
}

impl From<WorktreeRecord> for Record {
    fn from(record: WorktreeRecord) -> Self {
        let WorktreeRecord {
            path,
            branch,
            bare,
            locked,
            prunable,
        } = record;
        Self {
            path,
            branch,
            bare,
            locked,
            prunable,
        }
    }
}

impl From<Record> for WorktreeRecord {
    fn from(record: Record) -> Self {
        let Record {
            path,
            branch,
            bare,
            locked,
            prunable,
        } = record;
        Self {
            path,
            branch,
            bare,
            locked,
            prunable,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalWork {
    has_staged_changes: bool,
    has_tracked_edits: bool,
    has_untracked_files: bool,
}

impl From<WorktreeChanges> for LocalWork {
    fn from(changes: WorktreeChanges) -> Self {
        Self {
            has_staged_changes: changes.has_staged_changes,
            has_tracked_edits: changes.has_tracked_edits,
            has_untracked_files: changes.has_untracked_files,
        }
    }
}

impl From<LocalWork> for WorktreeChanges {
    fn from(changes: LocalWork) -> Self {
        Self {
            has_staged_changes: changes.has_staged_changes,
            has_tracked_edits: changes.has_tracked_edits,
            has_untracked_files: changes.has_untracked_files,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Failure {
    Repository,
    ChangedRepository,
    List,
    Metadata,
    Size,
    Timeout,
}

impl From<Failure> for WorktreeScanFailure {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Repository => Self::Repository,
            Failure::ChangedRepository => Self::ChangedRepository,
            Failure::List => Self::List,
            Failure::Metadata => Self::Metadata,
            Failure::Size => Self::Size,
            Failure::Timeout => Self::Timeout,
        }
    }
}

/// What the app found in a copy, or why it could not look.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Inspection {
    Failed {
        failure: Failure,
    },
    #[serde(rename_all = "camelCase")]
    Found {
        root: Vec<String>,
        /// The marker files of `Names` that lie in the copy's Git folder.
        owner_markers: Vec<String>,
        operations: Vec<String>,
        measured: bool,
        #[serde(default)]
        changes: Option<LocalWork>,
        /// The folders the open sessions work in, `null` when that is not known.
        #[serde(default)]
        active_folders: Option<Vec<Vec<String>>>,
    },
}

impl From<Inspection> for Result<WorktreeInspection, WorktreeScanFailure> {
    fn from(inspection: Inspection) -> Self {
        match inspection {
            Inspection::Failed { failure } => Err(failure.into()),
            Inspection::Found {
                root,
                owner_markers,
                operations,
                measured,
                changes,
                active_folders,
            } => Ok(WorktreeInspection {
                owner_markers: WorktreeOwner::ALL
                    .into_iter()
                    .filter(|owner| owner_markers.iter().any(|found| found == owner.marker()))
                    .collect(),
                operations,
                measured,
                changes: changes.map(WorktreeChanges::from),
                used_by_chat: active_folders
                    .map(|folders| folders.iter().any(|folder| lies_in(folder, &root))),
            }),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Standing {
    Tracked,
    Ignored,
    NotIgnored,
}

impl From<BuildFolderStanding> for Standing {
    fn from(standing: BuildFolderStanding) -> Self {
        match standing {
            BuildFolderStanding::Tracked => Self::Tracked,
            BuildFolderStanding::Ignored => Self::Ignored,
            BuildFolderStanding::NotIgnored => Self::NotIgnored,
        }
    }
}

impl From<Standing> for BuildFolderStanding {
    fn from(standing: Standing) -> Self {
        match standing {
            Standing::Tracked => Self::Tracked,
            Standing::Ignored => Self::Ignored,
            Standing::NotIgnored => Self::NotIgnored,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Finding {
    SymbolicLink,
    OtherFileSystem,
    ListedSeparately { standing: Standing },
    Measured { standing: Standing, tagged: bool },
    Failed { failure: Failure },
}

impl From<Finding> for BuildFolderFinding {
    fn from(finding: Finding) -> Self {
        match finding {
            Finding::SymbolicLink => Self::SymbolicLink,
            Finding::OtherFileSystem => Self::OtherFileSystem,
            Finding::ListedSeparately { standing } => Self::ListedSeparately(standing.into()),
            Finding::Measured { standing, tagged } => Self::Measured {
                standing: standing.into(),
                tagged,
            },
            Finding::Failed { failure } => Self::Failed(failure.into()),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Sized {
    #[serde(default)]
    bytes: Option<i64>,
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageCopy {
    #[serde(default)]
    branch: Option<String>,
    folder_name: String,
    #[serde(default)]
    bytes: Option<i64>,
    /// The owner's name, as `Assess` gave it.
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    changes: Option<LocalWork>,
    folders: Vec<PageFolder>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageFolder {
    path: String,
    #[serde(default)]
    bytes: Option<i64>,
    /// Whether the app offers to move this cache to the Trash.
    eligible: bool,
}

pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::Names => json!({
            "buildFolders": BUILD_FOLDER_NAMES,
            "operationMarkers": OPERATION_MARKERS,
            "ownerMarkers": WorktreeOwner::ALL.map(WorktreeOwner::marker),
            "agentMarkers": WorktreeOwner::ALL
                .into_iter()
                .filter(|owner| owner.manages_its_copies())
                .map(WorktreeOwner::marker)
                .collect::<Vec<_>>(),
            "cacheTag": CACHE_TAG_NAME,
            "cacheTagSignature": std::str::from_utf8(CACHE_TAG_SIGNATURE).ok()?,
        }),
        Rule::PageWords => json!({
            "repository": REPOSITORY,
            "chooseFolder": CHOOSE_FOLDER,
            "scan": SCAN,
            "scanning": SCANNING,
            "bySize": BY_SIZE,
            "measured": MEASURED,
            "measuredNote": MEASURED_NOTE,
            "owner": OWNER,
            "localWork": LOCAL_WORK,
            "noFolders": NO_FOLDERS,
            "copyPath": COPY_PATH,
        }),
        Rule::PageLines { copies } => {
            let measured = copies
                .iter()
                .flat_map(|copy| &copy.folders)
                .filter_map(|folder| folder.bytes)
                .fold(0, i64::saturating_add);
            json!({
                "measured": size_text(Some(measured)),
                "copies": copies.iter().map(page_copy).collect::<Vec<_>>(),
            })
        }
        Rule::Assess { record, inspection } => {
            let record = WorktreeRecord::from(record);
            if inspection.is_none() && !record.bare {
                return None;
            }
            let inspection = inspection.map(Result::from);
            let assessment = assess_worktree(&record, || {
                inspection.unwrap_or(Err(WorktreeScanFailure::Repository))
            });
            json!({
                "branch": assessment.branch,
                "owner": assessment.owner.map(WorktreeOwner::name),
                "ownerMarker": assessment.owner.map(WorktreeOwner::marker),
                "concerns": assessment
                    .concerns
                    .into_iter()
                    .map(WorktreeConcern::text)
                    .collect::<Vec<_>>(),
                "foldersInspected": assessment.folders_inspected,
                "mayOfferCleanup": assessment.may_offer_cleanup,
            })
        }
        Rule::BuildFolderStanding {
            listing_status,
            lists_files,
            ignore_status,
        } => json!(
            BuildFolderStanding::from_git(listing_status, lists_files, ignore_status)
                .map(Standing::from)
        ),
        Rule::BuildFolder {
            finding,
            may_offer_cleanup,
        } => {
            let report = report_build_folder(finding.into(), may_offer_cleanup);
            json!({
                "evidence": report.evidence,
                "concern": report.concern,
                "assessCleanup": report.assess_cleanup,
            })
        }
        Rule::RemoteHistory { branch } => {
            json!(RemoteHistory::from_git(branch.as_deref().map(str::as_bytes)).text())
        }
        Rule::ReportOrder { items } => {
            let mut places: Vec<(usize, Sized)> = items.into_iter().enumerate().collect();
            places.sort_by(|(_, left), (_, right)| {
                report_order((left.bytes, &left.path), (right.bytes, &right.path))
            });
            json!(
                places
                    .into_iter()
                    .map(|(place, _)| place)
                    .collect::<Vec<_>>()
            )
        }
        Rule::ScanFailure { failure } => json!(WorktreeScanFailure::from(failure).text()),
        Rule::ProjectFolder { common_directory } => json!(project_folder(&common_directory)),
    })
}

fn page_copy(copy: &PageCopy) -> Value {
    let owner = WorktreeOwner::ALL
        .into_iter()
        .find(|owner| copy.owner.as_deref() == Some(owner.name()));
    let (owner, owner_evidence) = owner_text(owner);
    let eligible: Vec<&PageFolder> = copy
        .folders
        .iter()
        .filter(|folder| folder.eligible)
        .collect();
    json!({
        "title": entry_title(copy.branch.as_deref(), &copy.folder_name),
        "size": size_text(copy.bytes),
        "owner": owner,
        "ownerEvidence": owner_evidence,
        "localWork": local_work_text(copy.changes.map(WorktreeChanges::from)),
        "eligible": (!eligible.is_empty()).then(|| eligible_text(
            eligible.iter().filter_map(|folder| folder.bytes).fold(0, i64::saturating_add)
        )),
        "folders": copy.folders.iter().map(|folder| json!({
            "size": size_text(folder.bytes),
            "question": folder.eligible.then(|| trash_question(&folder.path, folder.bytes)),
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_bridge::{query, query_about};

    fn ask(rule: &Value) -> Option<Value> {
        let question = json!({ "op": "workingCopiesRule", "rule": rule });
        let answer = query(&serde_json::to_vec(&question).unwrap())?;
        serde_json::from_slice::<Value>(&answer)
            .ok()?
            .get("result")
            .cloned()
    }

    fn read_as(file: &str, bytes: &[u8]) -> Value {
        let question = json!({ "op": "readGitOutput", "reading": { "file": file } });
        let answer = query_about(&serde_json::to_vec(&question).unwrap(), bytes).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()["result"].clone()
    }

    #[test]
    fn what_git_printed_comes_back_as_the_app_reads_it() {
        let list = b"worktree /tmp/a\nb\0branch refs/heads/feature\0locked\0\0";
        let records = read_as("worktreeList", list);
        assert_eq!(
            records,
            json!([{ "path": "/tmp/a\nb", "branch": "feature", "bare": false, "locked": true, "prunable": false }])
        );
        assert_eq!(
            read_as("worktreeList", b"worktree relative\0\0"),
            Value::Null
        );
        assert_eq!(
            read_as("indexShowsEveryPath", b"h 100644 a\0"),
            json!(false)
        );
        assert_eq!(
            read_as("statusChanges", b"?? \xff\0")["hasUntrackedFiles"],
            json!(true)
        );
        let arguments = read_as("statusArguments", b"filter.lfs.required\0");
        assert_eq!(
            arguments.as_array().unwrap()[..2],
            [json!("-c"), json!("core.hooksPath=/dev/null")]
        );
        assert!(
            arguments
                .as_array()
                .unwrap()
                .contains(&json!("filter.lfs.required=false"))
        );
    }

    #[test]
    fn a_copy_is_assessed_from_what_the_app_found_or_why_it_could_not_look() {
        let record = json!({ "path": "/r", "branch": "main", "bare": false, "locked": false, "prunable": false });
        let found = |folders: Value| {
            json!({ "rule": "assess", "record": record, "inspection": {
                "root": ["/", "r"], "ownerMarkers": ["mothership-worktree"], "operations": [],
                "measured": true, "activeFolders": folders,
                "changes": { "hasStagedChanges": false, "hasTrackedEdits": false, "hasUntrackedFiles": false },
            }})
        };
        let quiet = ask(&found(json!([["/", "rest"]]))).unwrap();
        assert_eq!(quiet["owner"], "Mothership");
        assert_eq!(quiet["mayOfferCleanup"], true);
        let used = ask(&found(json!([["/", "r", "src"]]))).unwrap();
        assert_eq!(
            used["concerns"],
            json!(["An observed chat uses this working copy."])
        );
        assert_eq!(ask(&found(Value::Null)).unwrap()["mayOfferCleanup"], false);

        let failed = ask(&json!({
            "rule": "assess", "record": record, "inspection": { "failure": "timeout" }
        }))
        .unwrap();
        assert_eq!(failed["foldersInspected"], false);
        assert_eq!(
            failed["concerns"][0],
            ask(&json!({ "rule": "scanFailure", "failure": "timeout" })).unwrap()
        );
        // Only a bare copy goes without a look.
        assert_eq!(ask(&json!({ "rule": "assess", "record": record })), None);
    }

    #[test]
    fn the_page_counts_the_measured_folders_and_the_caches_that_may_go() {
        let lines = ask(&json!({ "rule": "pageLines", "copies": [
            { "folderName": "web", "bytes": 5_000_000, "folders": [
                { "path": "/web/target", "bytes": 2_000_000, "eligible": true },
                { "path": "/web/build", "eligible": false },
                { "path": "/web/dist", "bytes": 1_000_000, "eligible": false },
            ]},
        ]}))
        .unwrap();
        assert_eq!(lines["measured"], "3 MB");
        let copy = &lines["copies"][0];
        assert_eq!(copy["title"], "web");
        assert_eq!(copy["owner"], "Unknown");
        assert_eq!(copy["eligible"], "2 MB in eligible caches");
        assert_eq!(copy["folders"][1]["size"], "Size unknown");
        assert_eq!(copy["folders"][1]["question"], Value::Null);
        assert!(
            copy["folders"][0]["question"]
                .as_str()
                .unwrap()
                .starts_with("/web/target\n\n2 MB.")
        );
        assert_eq!(
            ask(&json!({ "rule": "reportOrder", "items": [
                { "path": "/a" }, { "path": "/c", "bytes": 1 }, { "path": "/b", "bytes": 1 },
            ]})),
            Some(json!([2, 1, 0]))
        );
    }
}

//! One pass over the machine for the Swift app (`resource_sampler`, ADR-0032), and the report of
//! what it found (`resource_bridge`).
//!
//! The app makes the calls to macOS, because this library makes none. It sends what is cheap to
//! know of every process with everything else a pass starts from, once, as bytes beside the
//! question. What is dear and wanted of a few only — a path, arguments, an environment, a folder,
//! what a process costs — the pass asks for: one that lacks some answers `{"need": …}`, the app
//! adds them and asks again, as in `process_search_bridge`. A pass over a machine whose processes
//! were there the last time needs only what they cost, so it asks once.
//!
//! What a pass keeps for the next one crosses as `kept`, text the app stores and hands back. The
//! table of processes never crosses: the last answer is the report counted from it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::engine_bridge::{moment, snapshots};
use crate::memory_files::SessionRecord;
use crate::process::PathSpelling;
use crate::resource_bridge::{Machine as Memory, Ticks, kept_report, report_answer};
use crate::resource_sampler::{
    KnownProcesses, ProcessBasics, ProcessFacts, ProcessIdentity, ProcessUsage, SampledMachine,
    SystemTraits, sample,
};
use crate::resources::{MachineMemory, ProcessorTicks};

/// What the app answered so far; every list grows from one ask to the next.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Answers {
    paths: Vec<Answered<String>>,
    arguments: Vec<Answered<Vec<String>>>,
    environments: Vec<Answered<BTreeMap<String, String>>>,
    folders: Vec<Answered<String>>,
    usages: Vec<Answered<Usage>>,
}

/// One answer, `null` where the system said nothing.
#[derive(Deserialize)]
struct Answered<T> {
    #[serde(rename = "processID")]
    process_id: i32,
    value: Option<T>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
struct Usage {
    footprint: u64,
    resident: u64,
    cpu_time: f64,
    #[serde(rename = "finishedChildrenCPUTime")]
    finished_children_cpu_time: f64,
}

/// The bytes beside the question: what a pass starts from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    sampled_at: f64,
    /// The agent processes of the rows that are open.
    #[serde(rename = "rootProcessIDs")]
    root_process_ids: BTreeSet<i32>,
    sessions: Vec<SessionRecord>,
    /// The app itself, and the account it runs as.
    #[serde(rename = "ownProcessID")]
    own_process_id: i32,
    #[serde(rename = "userID")]
    user_id: u32,
    application_folders: Vec<String>,
    /// Every process: its number, its parent, its account, when it started and the short name the
    /// kernel keeps. A list each, for there are hundreds.
    processes: Vec<(i32, i32, u32, u64, String)>,
    memory: Option<Memory>,
    processor: Option<Ticks>,
    /// What the pass before this one answered under `kept` and `previous`; none for the first.
    kept: Option<String>,
    previous: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Paths,
    Arguments,
    Environments,
    Folders,
    Usages,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Paths => "paths",
            Self::Arguments => "arguments",
            Self::Environments => "environments",
            Self::Folders => "folders",
            Self::Usages => "usages",
        }
    }

    /// Whether what a process is depends on it.
    const fn says_what_a_process_is(self) -> bool {
        matches!(self, Self::Paths | Self::Arguments)
    }

    /// Whether it is read of no process but one the rules want it of. While it is not yet known
    /// what every process is, a pass would ask for these of processes it has no business with.
    const fn waits_for_what_processes_are(self) -> bool {
        matches!(self, Self::Environments | Self::Folders)
    }
}

/// The machine as the app has described it, and what a pass wanted beyond that.
struct Described {
    basics: BTreeMap<i32, ProcessBasics>,
    paths: BTreeMap<i32, Option<String>>,
    arguments: BTreeMap<i32, Option<Vec<String>>>,
    environments: BTreeMap<i32, Option<BTreeMap<String, String>>>,
    folders: BTreeMap<i32, Option<String>>,
    usages: BTreeMap<i32, Option<Usage>>,
    memory: Option<MachineMemory>,
    processor: Option<ProcessorTicks>,
    /// The variables wanted of an environment: the same for every process.
    variables: RefCell<BTreeSet<&'static str>>,
    owed: RefCell<BTreeMap<Kind, BTreeSet<i32>>>,
}

fn by_process<T>(answers: Vec<Answered<T>>) -> BTreeMap<i32, Option<T>> {
    answers
        .into_iter()
        .map(|answered| (answered.process_id, answered.value))
        .collect()
}

/// The app has not answered yet.
struct Owed;

impl Described {
    /// The answer kept under `kind`.
    fn answered<T: Clone>(
        &self,
        kind: Kind,
        answers: &BTreeMap<i32, Option<T>>,
        process_id: i32,
    ) -> Result<Option<T>, Owed> {
        answers.get(&process_id).cloned().ok_or_else(|| {
            self.owed
                .borrow_mut()
                .entry(kind)
                .or_default()
                .insert(process_id);
            Owed
        })
    }

    /// `{"need": {kind: […]}}` when the pass lacked an answer, and is thrown away for it.
    fn need(&self) -> Option<Value> {
        let owed = self.owed.borrow();
        let first_things_first = owed.keys().any(|kind| kind.says_what_a_process_is());
        let mut need: Map<String, Value> = owed
            .iter()
            .filter(|(kind, _)| !(first_things_first && kind.waits_for_what_processes_are()))
            .map(|(kind, process_ids)| (kind.name().to_owned(), json!(process_ids)))
            .collect();
        if need.is_empty() {
            return None;
        }
        if need.contains_key(Kind::Environments.name()) {
            need.insert("variables".to_owned(), json!(*self.variables.borrow()));
        }
        Some(json!({ "need": need }))
    }
}

impl SampledMachine for Described {
    fn process_ids(&self) -> Vec<i32> {
        self.basics.keys().copied().collect()
    }

    fn basics(&self, process_id: i32) -> Option<ProcessBasics> {
        self.basics.get(&process_id).cloned()
    }

    fn executable_path(&self, process_id: i32) -> Option<String> {
        self.answered(Kind::Paths, &self.paths, process_id).ok()?
    }

    fn arguments(&self, process_id: i32) -> Option<Vec<String>> {
        self.answered(Kind::Arguments, &self.arguments, process_id)
            .ok()?
    }

    fn environment_values(
        &self,
        process_id: i32,
        names: &BTreeSet<&'static str>,
    ) -> BTreeMap<String, String> {
        self.variables.borrow_mut().extend(names);
        self.answered(Kind::Environments, &self.environments, process_id)
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    fn working_directory(&self, process_id: i32) -> Option<String> {
        self.answered(Kind::Folders, &self.folders, process_id)
            .ok()?
    }

    /// One still owed reads as a process that cost nothing rather than as one that is gone, so
    /// that what else the pass wants of the process is asked for with it.
    fn usage(&self, process_id: i32) -> Option<ProcessUsage> {
        let nothing = Usage {
            footprint: 0,
            resident: 0,
            cpu_time: 0.0,
            finished_children_cpu_time: 0.0,
        };
        let usage = self
            .answered(Kind::Usages, &self.usages, process_id)
            .unwrap_or(Some(nothing))?;
        Some(ProcessUsage {
            footprint: usage.footprint,
            resident: usage.resident,
            cpu_time: usage.cpu_time,
            finished_children_cpu_time: usage.finished_children_cpu_time,
        })
    }

    fn memory(&self) -> Option<MachineMemory> {
        self.memory
    }

    fn processor_ticks(&self) -> Option<ProcessorTicks> {
        self.processor
    }
}

/// What a pass keeps, as text. Text this core cannot read is no memory at all: the pass then reads
/// afresh what it would have known.
#[derive(Serialize)]
struct Kept<'a>(Vec<(&'a ProcessIdentity, &'a ProcessFacts)>);

#[derive(Deserialize)]
struct Remembered(Vec<(ProcessIdentity, ProcessFacts)>);

fn remembered(kept: Option<&str>) -> KnownProcesses {
    kept.and_then(|text| serde_json::from_str::<Remembered>(text).ok())
        .map(|remembered| KnownProcesses::from_entries(remembered.0))
        .unwrap_or_default()
}

/// `{"report": …, "previous": …, "kept": …}` or `{"need": …}`; `None` when the bytes do not
/// describe a machine or a moment in them is not one this core holds.
pub(crate) fn answer(answers: Answers, bytes: &[u8]) -> Option<Value> {
    let start: Start = serde_json::from_slice(bytes).ok()?;
    let machine = Described {
        basics: start
            .processes
            .into_iter()
            .map(|(process_id, parent, user, started_at, name)| {
                let basics = ProcessBasics {
                    parent_process_id: parent,
                    account: Some(user.to_string()),
                    started_at,
                    command_name: name,
                };
                (process_id, basics)
            })
            .collect(),
        paths: by_process(answers.paths),
        arguments: by_process(answers.arguments),
        environments: by_process(answers.environments),
        folders: by_process(answers.folders),
        usages: by_process(answers.usages),
        memory: start.memory.map(Memory::memory),
        processor: start.processor.map(Ticks::ticks),
        variables: RefCell::default(),
        owed: RefCell::default(),
    };
    let system = SystemTraits {
        own_process_id: start.own_process_id,
        account: Some(start.user_id.to_string()),
        application_folders: start.application_folders,
        // launchd.
        adopter: Some(1),
        parent_number_may_be_stale: false,
        spelling: PathSpelling::default(),
        paths_ignore_case: false,
    };
    let mut known = remembered(start.kept.as_deref());
    let table = sample(
        &machine,
        &system,
        &mut known,
        &start.root_process_ids,
        moment(start.sampled_at)?,
    );
    if let Some(need) = machine.need() {
        return Some(need);
    }
    let previous = start.previous.as_deref().and_then(kept_report);
    let mut answer = report_answer(&table, &snapshots(start.sessions)?, previous.as_ref())?;
    answer.insert(
        "kept".to_owned(),
        json!(serde_json::to_string(&Kept(known.entries())).ok()?),
    );
    Some(Value::Object(answer))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};

    use crate::engine_bridge::{moment, query_about, snapshots};
    use crate::process::PathSpelling;
    use crate::resource_bridge::report_answer;
    use crate::resource_sampler::{
        KnownProcesses, ProcessBasics, ProcessUsage, SampledMachine, SystemTraits, sample,
    };
    use crate::resources::{MachineMemory, ProcessorTicks};

    const CODEX: &str = "/Applications/ChatGPT.app/Contents/Resources/codex";
    const ME: u32 = 501;

    struct Process {
        parent: i32,
        user: u32,
        started_at: u64,
        name: &'static str,
        path: Option<&'static str>,
        arguments: &'static [&'static str],
        environment: &'static [(&'static str, &'static str)],
        folder: Option<&'static str>,
        costs: Option<u64>,
    }

    fn process(parent: i32, name: &'static str, path: &'static str) -> Process {
        Process {
            parent,
            user: ME,
            started_at: 1,
            name,
            path: Some(path),
            arguments: &[],
            environment: &[],
            folder: None,
            costs: Some(100),
        }
    }

    /// A machine that keeps which environments were read of it.
    #[derive(Default)]
    struct Fake {
        processes: BTreeMap<i32, Process>,
        environments_read: RefCell<Vec<i32>>,
    }

    impl SampledMachine for Fake {
        fn process_ids(&self) -> Vec<i32> {
            self.processes.keys().copied().collect()
        }

        fn basics(&self, process_id: i32) -> Option<ProcessBasics> {
            let process = self.processes.get(&process_id)?;
            Some(ProcessBasics {
                parent_process_id: process.parent,
                account: Some(process.user.to_string()),
                started_at: process.started_at,
                command_name: process.name.to_owned(),
            })
        }

        fn executable_path(&self, process_id: i32) -> Option<String> {
            self.processes.get(&process_id)?.path.map(str::to_owned)
        }

        fn arguments(&self, process_id: i32) -> Option<Vec<String>> {
            let arguments = self.processes.get(&process_id)?.arguments;
            Some(arguments.iter().map(|word| (*word).to_owned()).collect())
        }

        fn environment_values(
            &self,
            process_id: i32,
            names: &BTreeSet<&'static str>,
        ) -> BTreeMap<String, String> {
            self.environments_read.borrow_mut().push(process_id);
            self.processes
                .get(&process_id)
                .into_iter()
                .flat_map(|process| process.environment)
                .filter(|(name, _)| names.contains(name))
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect()
        }

        fn working_directory(&self, process_id: i32) -> Option<String> {
            self.processes.get(&process_id)?.folder.map(str::to_owned)
        }

        fn usage(&self, process_id: i32) -> Option<ProcessUsage> {
            Some(ProcessUsage {
                footprint: self.processes.get(&process_id)?.costs?,
                resident: 1,
                cpu_time: 2.5,
                finished_children_cpu_time: 0.5,
            })
        }

        fn memory(&self) -> Option<MachineMemory> {
            None
        }

        fn processor_ticks(&self) -> Option<ProcessorTicks> {
            None
        }
    }

    /// Two rows, one of them under Codex's server in its application; an orphan of each kind; a
    /// process of another account and one the system will say nothing of.
    fn machine() -> Fake {
        const THREAD: &[(&str, &str)] = &[("CODEX_THREAD_ID", "thread-1"), ("PATH", "/bin")];
        let processes = [
            (1, process(0, "launchd", "/sbin/launchd")),
            (10, process(1, "zsh", "/bin/zsh")),
            (20, process(10, "2.1.334", "/opt/claude/versions/2.1.334")),
            (21, process(20, "node", "/usr/local/bin/node")),
            (
                30,
                process(
                    1,
                    "ChatGPT",
                    "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT",
                ),
            ),
            (
                31,
                Process {
                    arguments: &["codex", "app-server"],
                    ..process(30, "codex", CODEX)
                },
            ),
            (
                32,
                Process {
                    environment: THREAD,
                    folder: Some("/Users/me/orchard"),
                    ..process(31, "zsh", "/bin/zsh")
                },
            ),
            (
                33,
                Process {
                    environment: THREAD,
                    ..process(32, "cargo", "/opt/cargo")
                },
            ),
            // A `codex` that is no server, and one whose arguments the system keeps.
            (34, process(10, "codex", "/usr/local/bin/codex")),
            (
                40,
                Process {
                    environment: &[("CLAUDE_CODE_SESSION_ID", "session-1")],
                    ..process(1, "vite", "/opt/vite")
                },
            ),
            (41, process(40, "esbuild", "/opt/esbuild")),
            (42, process(1, "quiet", "/opt/quiet")),
            // An installed application a thread's command opened is nobody's leftover.
            (
                43,
                Process {
                    environment: THREAD,
                    ..process(1, "OrbStack", "/Applications/OrbStack.app/OrbStack")
                },
            ),
            (
                50,
                Process {
                    user: 0,
                    environment: THREAD,
                    ..process(1, "daemon", "/usr/libexec/daemon")
                },
            ),
            (
                60,
                Process {
                    path: None,
                    costs: None,
                    ..process(20, "gone", "")
                },
            ),
        ];
        Fake {
            processes: processes.into_iter().collect(),
            environments_read: RefCell::default(),
        }
    }

    fn sessions() -> Value {
        json!([{
            "id": "claude:a", "source": "claude", "arrivalIndex": 0, "mode": "unknown",
            "phase": "executing", "activities": [], "lastObservedAt": 1000.0, "agentProcessID": 20,
        }])
    }

    /// Drives a pass as the app does: the answer that carries a report, and how many times the
    /// core was asked.
    fn through_the_bridge(fake: &Fake, at: f64, last: Option<&Value>) -> (Value, usize) {
        let processes: Vec<Value> = fake
            .processes
            .iter()
            .map(|(id, it)| json!([id, it.parent, it.user, it.started_at, it.name]))
            .collect();
        let start = json!({
            "sampledAt": at, "rootProcessIDs": [20], "sessions": sessions(), "ownProcessID": 10,
            "userID": ME, "applicationFolders": ["/Applications/"], "processes": processes,
            "memory": null, "processor": null,
            "kept": last.map(|last| &last["kept"]), "previous": last.map(|last| &last["previous"]),
        })
        .to_string();
        let mut answers: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for asked in 1..=8 {
            let question = json!({ "op": "sampleResources", "answers": answers }).to_string();
            let bytes = query_about(question.as_bytes(), start.as_bytes()).expect("an answer");
            let result = serde_json::from_slice::<Value>(&bytes).unwrap()["result"].take();
            let Some(need) = result.get("need") else {
                return (result, asked);
            };
            let ids = |kind: &str| -> Vec<i32> {
                serde_json::from_value(need.get(kind).cloned().unwrap_or(json!([]))).unwrap()
            };
            let mut add = |kind: &str, answer: &dyn Fn(i32) -> Value| {
                let known = answers.entry(kind.to_owned()).or_default();
                for id in ids(kind) {
                    assert!(
                        !known.iter().any(|one| one["processID"] == id),
                        "{kind} of {id} asked for twice"
                    );
                    known.push(json!({ "processID": id, "value": answer(id) }));
                }
            };
            add("paths", &|id| json!(fake.executable_path(id)));
            add("arguments", &|id| json!(fake.arguments(id)));
            add("folders", &|id| json!(fake.working_directory(id)));
            add("usages", &|id| {
                json!(fake.usage(id).map(|usage| json!({
                    "footprint": usage.footprint, "resident": usage.resident,
                    "cpuTime": usage.cpu_time,
                    "finishedChildrenCPUTime": usage.finished_children_cpu_time,
                })))
            });
            let names = if need.get("environments").is_some() {
                assert_eq!(
                    need["variables"],
                    json!(["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"])
                );
                BTreeSet::from(["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"])
            } else {
                BTreeSet::new()
            };
            add("environments", &|id| {
                json!(fake.environment_values(id, &names))
            });
        }
        panic!("a pass that never ends");
    }

    fn directly(
        fake: &Fake,
        at: f64,
        known: &mut KnownProcesses,
    ) -> crate::resources::ProcessTable {
        let system = SystemTraits {
            own_process_id: 10,
            account: Some(ME.to_string()),
            application_folders: vec!["/Applications/".to_owned()],
            adopter: Some(1),
            parent_number_may_be_stale: false,
            spelling: PathSpelling::default(),
            paths_ignore_case: false,
        };
        sample(
            fake,
            &system,
            known,
            &BTreeSet::from([20]),
            moment(at).unwrap(),
        )
    }

    fn read(fake: &Fake) -> Vec<i32> {
        let mut read = fake.environments_read.take();
        read.sort_unstable();
        read
    }

    /// A pass that lacks answers goes on with nothing in their place, and must not take that for
    /// what the machine said: the report, and which environments are read, are those of a pass
    /// that asks the machine itself.
    #[test]
    fn a_pass_in_questions_finds_what_a_pass_over_the_machine_does() {
        let mut fake = machine();
        let rows = snapshots(serde_json::from_value(sessions()).unwrap()).unwrap();
        let mut known = KnownProcesses::default();

        let table = directly(&fake, 1000.0, &mut known);
        let expected = report_answer(&table, &rows, None).unwrap();
        let environments = read(&fake);
        let (first, _) = through_the_bridge(&fake, 1000.0, None);
        assert_eq!(first["previous"], expected["previous"]);
        assert_eq!(first["report"], expected["report"]);
        assert_eq!(read(&fake), environments);
        assert_eq!(environments, [31, 32, 33, 40, 41, 42]);

        // A command that came since: nothing is read again but it.
        fake.processes.insert(
            35,
            Process {
                environment: &[("CODEX_THREAD_ID", "thread-2")],
                ..process(31, "git", "/usr/bin/git")
            },
        );
        let previous = crate::resource_bridge::kept_report(first["previous"].as_str().unwrap());
        let table = directly(&fake, 1005.0, &mut known);
        let expected = report_answer(&table, &rows, previous.as_ref()).unwrap();
        assert_eq!(read(&fake), [35]);
        let (second, _) = through_the_bridge(&fake, 1005.0, Some(&first));
        assert_eq!(second["previous"], expected["previous"]);
        assert_eq!(read(&fake), [35]);
    }

    /// What the monitor does every five seconds: one ask for what the processes cost, one answer.
    #[test]
    fn a_pass_over_processes_already_known_asks_once() {
        let fake = machine();
        let (first, _) = through_the_bridge(&fake, 1000.0, None);
        assert_eq!(through_the_bridge(&fake, 1005.0, Some(&first)).1, 2);
    }

    #[test]
    fn a_memory_that_does_not_read_is_none() {
        let fake = machine();
        let (first, _) = through_the_bridge(&fake, 1000.0, None);
        read(&fake);
        let broken = json!({ "kept": "not a memory", "previous": first["previous"] });
        let (second, _) = through_the_bridge(&fake, 1005.0, Some(&broken));
        assert_eq!(read(&fake), [31, 32, 33, 40, 41, 42]);
        assert_eq!(second["kept"], first["kept"]);
    }
}

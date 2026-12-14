//! The live Windows kernel asked about this test's own process and the machine: the Windows form
//! of `testLiveKernelReportsThisProcess`, and one pass over the real machine.
#![cfg(windows)]

use std::collections::BTreeSet;

use agent_watch_core::Moment;
use agent_watch_lookup::resource_sampler::{ProcessKernel, ProcessResourceSampler};

fn own() -> i32 {
    i32::try_from(std::process::id()).unwrap()
}

#[test]
fn live_kernel_reports_this_process() {
    let kernel = ProcessKernel::live();
    let usage = (kernel.usage)(own()).unwrap();
    let basics = (kernel.basics)(own()).unwrap();

    assert!(usage.footprint > 0 && usage.resident > 0);
    // The footprint is the private working set, Task Manager's Memory: a part of the working set,
    // never more than it.
    assert!(usage.footprint <= usage.resident, "{usage:?}");
    // Work until the processor time moves: Windows counts it in scheduler ticks of about 15 ms,
    // so a short burst of work may not show at all.
    let started = std::time::Instant::now();
    let mut sum = 0_u64;
    let mut value = 0_u64;
    while (kernel.usage)(own()).unwrap().cpu_time == 0.0 {
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
        for _ in 0..1_000_000 {
            value = value.wrapping_add(1);
            sum = sum.wrapping_add(std::hint::black_box(value * value));
        }
    }
    // The time may have moved before the loop, which then does no work at all.
    std::hint::black_box(sum);
    assert_eq!(kernel.own_process_id, own());
    assert!(basics.account.is_some());
    assert_eq!(basics.account, kernel.account);
    // The program's name without `.exe`, as the core reads a name from a path.
    assert!(
        !basics.command_name.is_empty() && !basics.command_name.to_lowercase().ends_with(".exe"),
        "{}",
        basics.command_name
    );
    // The parent is the test runner's caller, which started before this process.
    let parent = (kernel.basics)(basics.parent_process_id).unwrap();
    assert!(parent.started_at <= basics.started_at);

    let memory = (kernel.machine_memory)().unwrap();
    assert!(memory.physical > 0);
    let used = memory.used.unwrap();
    assert!(used > 0 && used <= memory.physical);
    assert!(memory.swap_used <= memory.swap_total);
    let ticks = (kernel.processor_ticks)().unwrap();
    assert!(ticks.total > ticks.busy);
    assert_eq!(
        ticks.cores as usize,
        std::thread::available_parallelism().unwrap().get()
    );
}

/// A process of another account is never this account's: the System process (4) does not answer
/// at all, and a service's token, where it opens, names another account.
#[test]
fn a_process_of_another_account_is_not_ours() {
    let kernel = ProcessKernel::live();
    // The System process (4) does not open for a standard account; where it does, from an
    // elevated one, its account is not this one.
    assert!((kernel.basics)(4).is_none_or(|system| system.account != kernel.account));
    let ids = (kernel.list_process_ids)();
    assert!(ids.contains(&own()) && ids.contains(&4));
    let others = ids
        .iter()
        .filter_map(|&id| (kernel.basics)(id))
        .filter(|basics| basics.account.is_some() && basics.account != kernel.account)
        .count();
    let without_account = ids
        .iter()
        .filter_map(|&id| (kernel.basics)(id))
        .filter(|basics| basics.account.is_none())
        .count();
    // On a desktop, services run as other accounts; which of them a token answers for is the
    // system's to say, so only that some are told apart is asserted.
    assert!(others + without_account > 0, "{others} {without_account}");
}

/// A real tree opened as every row's is, through `OpenProcess`, not this process's own pseudo
/// handle: a `cmd.exe` that started another, and an unrelated one beside them.
#[test]
fn a_real_tree_below_a_root_is_sampled_with_its_cost() {
    use std::process::{Command, Stdio};
    let mut root = Command::new("cmd.exe")
        .args(["/d", "/c", "cmd.exe /d /c set /p line="])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut sibling = Command::new("cmd.exe")
        .args(["/d", "/c", "set /p line="])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let root_id = i32::try_from(root.id()).unwrap();
    let sibling_id = i32::try_from(sibling.id()).unwrap();
    let mut sampler = ProcessResourceSampler::new(ProcessKernel::live());

    // The inner `cmd.exe` takes a moment to start.
    let mut table = None;
    for _ in 0..50 {
        let found = sampler.sample(
            &BTreeSet::from([root_id]),
            Moment::from_unix_nanoseconds(1_000_000_000),
        );
        if found
            .processes
            .iter()
            .any(|process| process.parent_process_id == root_id && process.name == "cmd")
        {
            table = Some(found);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = root.kill();
    let _ = sibling.kill();
    let _ = root.wait();
    let _ = sibling.wait();

    let table = table.expect("the inner cmd under the root");
    let below_root = |process: &&agent_watch_core::resources::SampledProcess| {
        process.process_id == root_id || process.parent_process_id == root_id
    };
    let tree: Vec<_> = table.processes.iter().filter(below_root).collect();
    // The root, its `cmd.exe` and the console host Windows gives the root.
    assert!(tree.len() >= 2, "{tree:?}");
    assert!(
        table
            .processes
            .iter()
            .all(|process| process.process_id != sibling_id)
    );
    let inner = tree
        .iter()
        .find(|process| process.parent_process_id == root_id && process.name == "cmd")
        .unwrap();
    let outer = tree
        .iter()
        .find(|process| process.process_id == root_id)
        .unwrap();
    assert_eq!(outer.name, "cmd");
    for process in [outer, inner] {
        assert!(process.footprint > 0 && process.resident > 0, "{process:?}");
        assert!(process.started_at.is_some());
    }
}

/// One pass over the real machine with this process as a row's root: the pass finds it and
/// reads nothing it may not.
#[test]
fn one_pass_over_the_machine_finds_a_root() {
    let mut sampler = ProcessResourceSampler::new(ProcessKernel::live());
    let started = std::time::Instant::now();
    let table = sampler.sample(
        &BTreeSet::from([own()]),
        Moment::from_unix_nanoseconds(1_000_000_000),
    );
    let elapsed = started.elapsed();
    // This process is Agent Watch's own here, and Agent Watch is counted on its own line.
    assert!(table.agent_watch.is_some());
    assert!(table.machine.is_some() && table.processor.is_some());
    assert!(
        table
            .processes
            .iter()
            .all(|process| process.markers.is_empty() && process.working_directory.is_none())
    );
    eprintln!(
        "one pass: {elapsed:?}, {} processes in the table",
        table.processes.len()
    );
}

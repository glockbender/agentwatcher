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
    // Some work so that the processor time is above zero.
    let mut sum = 0_u64;
    for value in 0..5_000_000_u64 {
        sum = sum.wrapping_add(value * value);
    }
    assert!(sum > 0);
    assert!((kernel.usage)(own()).unwrap().cpu_time > 0.0);
    assert_eq!(kernel.own_process_id, own());
    assert!(basics.account.is_some());
    assert_eq!(basics.account, kernel.account);
    assert!(
        std::path::Path::new(&basics.command_name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe")),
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
    assert!((kernel.basics)(4).is_none());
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

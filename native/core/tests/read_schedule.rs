//! When a transcript is next read, from the last read and the most recent hook.
//!
//! The cases the Swift `TranscriptReadScheduleTests` held, under their names; the schedule is
//! the core's alone now.

mod support;

use std::time::Duration;

use agent_watch_core::{Moment, TranscriptReadSchedule};
use support::{moment, seconds};

const SCHEDULE: TranscriptReadSchedule = TranscriptReadSchedule {
    floor: Duration::from_secs(5),
    idle: Duration::from_secs(10),
    coalesce_window: Duration::from_millis(500),
};

fn last_read() -> Moment {
    moment(1_000)
}

#[test]
fn first_hook_at_the_scheduling_anchor_has_not_already_been_read() {
    assert_eq!(
        SCHEDULE.next_read(last_read(), Some(last_read()), true),
        last_read().after(seconds(5))
    );
}

#[test]
fn with_no_hook_the_next_read_falls_on_the_idle_interval() {
    assert_eq!(
        SCHEDULE.next_read(last_read(), None, false),
        last_read().after(seconds(10))
    );
}

#[test]
fn a_hook_long_after_the_last_read_pulls_the_read_forward_to_just_after_itself() {
    let hook = last_read().after(seconds(7));

    assert_eq!(
        SCHEDULE.next_read(last_read(), Some(hook), false),
        hook.after(Duration::from_millis(500))
    );
}

#[test]
fn a_hook_arriving_just_after_a_read_waits_out_the_floor_rather_than_reading_again() {
    let hook = last_read().after(Duration::from_millis(200));

    assert_eq!(
        SCHEDULE.next_read(last_read(), Some(hook), false),
        last_read().after(seconds(5))
    );
}

#[test]
fn a_hook_never_pushes_an_already_due_read_later() {
    let hook = last_read().after(Duration::from_millis(9_800));

    assert_eq!(
        SCHEDULE.next_read(last_read(), Some(hook), false),
        last_read().after(seconds(10))
    );
}

#[test]
fn one_hook_only_accelerates_the_first_read_that_covers_it() {
    let hook = last_read().after(seconds(1));
    let first = SCHEDULE.next_read(last_read(), Some(hook), false);
    let second = SCHEDULE.next_read(first, Some(hook), false);
    let third = SCHEDULE.next_read(second, Some(hook), false);

    assert_eq!(first, last_read().after(seconds(5)));
    assert_eq!(second, first.after(seconds(10)));
    assert_eq!(third, second.after(seconds(10)));
    assert_eq!(
        SCHEDULE.next_read(hook, Some(hook), false),
        hook.after(seconds(10))
    );
}

#[test]
fn a_hook_arriving_during_a_read_still_accelerates_the_following_read() {
    // `last_read_at` is the read's start, not the time its background work finishes.
    assert_eq!(
        SCHEDULE.next_read(last_read(), Some(last_read().after(seconds(2))), false),
        last_read().after(seconds(5))
    );
}

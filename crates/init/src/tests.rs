use core::cell::RefCell;
use std::{thread_local, vec::Vec};

use crate::{Stage, Task, run_tasks};

thread_local! {
    /// The names of the tasks that ran on this thread, in order.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Declares a task that records when it runs.
macro_rules! task {
    (
        $task:ident = $name:literal
        $(, requires: [$($requires:expr),*])?
        $(, entails: [$($entails:expr),*])?
    ) => {
        static $task: Task = crate::__task!(
            $task,
            $name,
            [$($(&$requires),*)?],
            [$($(&$entails),*)?],
            || RAN.with(|ran| ran.borrow_mut().push($name)),
        );
    };
}

#[test]
fn tasks_run_in_the_order_of_their_stages() {
    static A: Stage = Stage::new("a");
    static B: Stage = Stage::new("b");
    task!(LAST = "last", requires: [B]);
    task!(MIDDLE = "middle", requires: [A], entails: [B]);
    task!(FIRST = "first", entails: [A]);

    run_tasks([&LAST, &MIDDLE, &FIRST].into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), ["first", "middle", "last"]);
}

#[test]
fn stages_wait_for_all_tasks_that_entail_them() {
    static A: Stage = Stage::new("a");
    task!(AFTER = "after", requires: [A]);
    task!(ONE = "one", entails: [A]);
    task!(TWO = "two", entails: [A]);

    run_tasks([&AFTER, &ONE, &TWO].into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), ["one", "two", "after"]);
}

#[test]
fn tasks_wait_for_all_stages_they_require() {
    static A: Stage = Stage::new("a");
    static B: Stage = Stage::new("b");
    task!(BOTH = "both", requires: [A, B]);
    task!(SLOW = "slow", requires: [A], entails: [B]);
    task!(FAST = "fast", entails: [A]);

    run_tasks([&BOTH, &SLOW, &FAST].into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), ["fast", "slow", "both"]);
}

#[test]
fn stages_without_tasks_are_reached() {
    static NOBODY: Stage = Stage::new("nobody");
    task!(TASK = "task", requires: [NOBODY]);

    run_tasks([&TASK].into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), ["task"]);
}

#[test]
fn goals_only_run_what_they_need() {
    static EARLY: Stage = Stage::new("early");
    static GOAL: Stage = Stage::new("goal");
    task!(AFTER_GOAL = "after-goal", requires: [GOAL]);
    task!(UNRELATED = "unrelated");
    task!(NEEDED = "needed", requires: [EARLY], entails: [GOAL]);
    task!(NEEDED_EARLY = "needed-early", entails: [EARLY]);
    let tasks = [&AFTER_GOAL, &UNRELATED, &NEEDED, &NEEDED_EARLY];

    run_tasks(tasks.into_iter(), Some(&GOAL));
    assert_eq!(RAN.with(|ran| ran.take()), ["needed-early", "needed"]);

    // The rest runs later, without running tasks again.
    run_tasks(tasks.into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), ["after-goal", "unrelated"]);
    run_tasks(tasks.into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), [] as [&str; 0]);
}

#[test]
fn goals_reached_by_earlier_runs_run_nothing() {
    static GOAL: Stage = Stage::new("goal");
    task!(NEEDED = "needed", entails: [GOAL]);
    task!(LATER = "later", requires: [GOAL]);
    let tasks = [&NEEDED, &LATER];

    run_tasks(tasks.into_iter(), Some(&GOAL));
    assert_eq!(RAN.with(|ran| ran.take()), ["needed"]);
    run_tasks(tasks.into_iter(), Some(&GOAL));
    assert_eq!(RAN.with(|ran| ran.take()), [] as [&str; 0]);
    run_tasks(tasks.into_iter(), None);
    assert_eq!(RAN.with(|ran| ran.take()), ["later"]);
}

#[test]
#[should_panic = "cycle"]
fn cycles_are_detected() {
    static A: Stage = Stage::new("a");
    static B: Stage = Stage::new("b");
    task!(ONE = "one", requires: [A], entails: [B]);
    task!(TWO = "two", requires: [B], entails: [A]);

    run_tasks([&ONE, &TWO].into_iter(), None);
}

static BUILTIN: Stage = Stage::new("builtin");

crate::task! {
    name: "builtin",
    entails: [&BUILTIN],
    run: || RAN.with(|ran| ran.borrow_mut().push("builtin")),
}

// Miri does not support the symbols the linker defines around the section.
#[cfg(not(miri))]
#[test]
fn builtin_tasks_are_found_and_run() {
    let tasks = crate::builtin();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].name(), "builtin");

    crate::run(Some(&BUILTIN));
    assert_eq!(RAN.with(|ran| ran.take()), ["builtin"]);
}

#![no_std]

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;

use core::{
    cell::{Cell, UnsafeCell},
    ptr::NonNull,
};

use intrusive::{Links, List, Node};
use sync::Spinlock;

/// Held while running tasks, which makes the state of the initgraph [`Sync`].
static RUNNING: Spinlock<()> = Spinlock::new(());

/// A point during initialization.
pub struct Stage {
    name: &'static str,
    /// Only used while holding [`RUNNING`].
    state: UnsafeCell<StageState>,
}

struct StageState {
    /// The edges of the tasks that entail the stage.
    entailed_by: List<Edge>,
    /// The edges of the tasks that require the stage.
    required_by: List<Edge>,
    /// How many tasks that entail the stage have not run yet. The stage is
    /// reached once this is 0.
    pending: usize,
    /// Whether the tasks that entail the stage are wanted.
    wanted: bool,
}

// SAFETY: The state is only used while holding `RUNNING`.
unsafe impl Sync for Stage {}

impl Stage {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            state: UnsafeCell::new(StageState {
                entailed_by: List::new(),
                required_by: List::new(),
                pending: 0,
                wanted: false,
            }),
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// # Safety
    ///
    /// The caller holds [`RUNNING`] and does not use the state of the stage
    /// otherwise while the reference is alive.
    #[allow(clippy::mut_from_ref)]
    unsafe fn state(&self) -> &mut StageState {
        // SAFETY: Ensured by the caller.
        unsafe { &mut *self.state.get() }
    }
}

/// A step of initialization, declared with [`task!`].
pub struct Task {
    name: &'static str,
    requires: &'static [Edge],
    entails: &'static [Edge],
    run: fn(),
    /// Links into the queues of [`run_tasks`].
    links: Links<Task>,
    // The following are only used while holding `RUNNING`.
    /// Whether the task is needed by the goal of a [`run`].
    wanted: Cell<bool>,
    /// Whether [`Self::unreached`] is counted, which happens once the task is
    /// wanted.
    counted: Cell<bool>,
    /// How many stages that the task requires are not reached yet.
    unreached: Cell<usize>,
    done: Cell<bool>,
    /// Whether the edges are linked into the lists of their stages.
    linked: Cell<bool>,
}

// SAFETY: The cells and links are only used while holding `RUNNING`.
unsafe impl Sync for Task {}

// SAFETY: The links are only used for the queues of tasks.
unsafe impl Node for Task {
    fn links(&self) -> &Links<Self> {
        &self.links
    }
}

impl Task {
    #[doc(hidden)]
    pub const fn new(
        name: &'static str,
        requires: &'static [Edge],
        entails: &'static [Edge],
        run: fn(),
    ) -> Self {
        Self {
            name,
            requires,
            entails,
            run,
            links: Links::new(),
            wanted: Cell::new(false),
            counted: Cell::new(false),
            unreached: Cell::new(0),
            done: Cell::new(false),
            linked: Cell::new(false),
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// An edge between a [`Task`] and a [`Stage`] it requires or entails, which
/// is linked into a list of the stage.
#[doc(hidden)]
pub struct Edge {
    task: &'static Task,
    stage: &'static Stage,
    links: Links<Edge>,
}

// SAFETY: The links are only used while holding `RUNNING`.
unsafe impl Sync for Edge {}

// SAFETY: The links are only used for the lists of the stage.
unsafe impl Node for Edge {
    fn links(&self) -> &Links<Self> {
        &self.links
    }
}

impl Edge {
    pub const fn new(task: &'static Task, stage: &'static Stage) -> Self {
        Self {
            task,
            stage,
            links: Links::new(),
        }
    }
}

/// Declares a [`Task`] of the kernel's initgraph, which [`run`] finds.
///
/// Like modules, tasks are placed into a section of the kernel image, so the
/// kernel image has to link the crate that declares them.
#[macro_export]
macro_rules! task {
    (
        name: $name:expr,
        $(requires: [$($requires:expr),* $(,)?],)?
        $(entails: [$($entails:expr),* $(,)?],)?
        run: $run:expr $(,)?
    ) => {
        // See `module::module!` for why the static is in a constant.
        const _: () = {
            #[used]
            #[unsafe(link_section = ".init_tasks")]
            static TASK: $crate::Task = $crate::__task!(
                TASK,
                $name,
                [$($($requires),*)?],
                [$($($entails),*)?],
                $run,
            );
        };
    };
}

/// Returns a [`Task`] for the static `$task`, with its edges.
#[doc(hidden)]
#[macro_export]
macro_rules! __task {
    ($task:ident, $name:expr, [$($requires:expr),*], [$($entails:expr),*], $run:expr $(,)?) => {{
        static REQUIRES: [$crate::Edge; <[&str]>::len(&[$(stringify!($requires)),*])] =
            [$($crate::Edge::new(&$task, $requires)),*];
        static ENTAILS: [$crate::Edge; <[&str]>::len(&[$(stringify!($entails)),*])] =
            [$($crate::Edge::new(&$task, $entails)),*];
        $crate::Task::new($name, &REQUIRES, &ENTAILS, $run)
    }};
}

// The linker scripts align the section to 8 bytes.
base::static_assert!(align_of::<Task>() <= 8);

/// Returns the tasks built into the kernel.
pub fn builtin() -> &'static [Task] {
    unsafe extern "C" {
        // The start and end of the section, defined by the linker script of
        // the kernel, or by `tests.ld` in tests. Only their addresses are
        // used.
        static __init_tasks_begin: u8;
        static __init_tasks_end: u8;
    }

    let begin = (&raw const __init_tasks_begin).cast::<Task>();
    let end = (&raw const __init_tasks_end).cast::<Task>();
    // SAFETY: The symbols mark the start and end of the same section, which
    // holds a whole number of `Task`s.
    let len = unsafe { end.offset_from_unsigned(begin) };
    // SAFETY: The section is an array of `Task`s: it only holds statics of
    // that type from `task!`, which the linker places without padding, as a
    // type's size is a multiple of its alignment. Their state is only changed
    // through cells.
    unsafe { core::slice::from_raw_parts(begin, len) }
}

/// Runs the [built-in](builtin) tasks that `goal` needs, or all of them, in
/// the order of their stages. Tasks that already ran are skipped.
///
/// Tasks must not call this.
///
/// # Panics
///
/// Panics if a task cannot run, as the stages it requires form a cycle.
pub fn run(goal: Option<&'static Stage>) {
    run_tasks(builtin().iter(), goal);
}

/// See [`run`]. Takes time linear in the number of tasks and edges.
pub(crate) fn run_tasks<I>(tasks: I, goal: Option<&'static Stage>)
where
    I: Iterator<Item = &'static Task> + Clone,
{
    let _guard = RUNNING.lock();

    // SAFETY: We hold `RUNNING`, and use the state of one stage at a time
    // in all of the following.
    unsafe {
        for task in tasks.clone() {
            link(task);
        }

        match goal {
            Some(goal) => want_stage(goal),
            None => tasks.clone().for_each(|task| task.wanted.set(true)),
        }

        let mut ready = List::<Task>::new();
        for task in tasks.clone() {
            if task.wanted.get() && !task.counted.replace(true) {
                count(task);
                if task.unreached.get() == 0 {
                    ready.push_back(NonNull::from(task));
                }
            }
        }

        while let Some(task) = ready.pop_front() {
            let task = task.as_ref();
            klog::debug!("Running task {}", task.name);
            (task.run)();
            task.done.set(true);

            for edge in task.entails {
                let stage = edge.stage.state();
                stage.pending -= 1;
                if stage.pending != 0 {
                    continue;
                }
                for edge in stage.required_by.iter() {
                    let waiting = edge.task;
                    if !waiting.counted.get() || waiting.done.get() {
                        continue;
                    }
                    let unreached = waiting.unreached.get() - 1;
                    waiting.unreached.set(unreached);
                    if unreached == 0 {
                        ready.push_back(NonNull::from(waiting));
                    }
                }
            }
        }
    }

    let mut stuck = tasks
        .filter(|task| task.wanted.get() && !task.done.get())
        .peekable();
    if stuck.peek().is_some() {
        for task in stuck {
            klog::error!("Task {} cannot run, it is part of a cycle", task.name);
        }
        panic!("the initgraph has a cycle");
    }
}

/// Links the edges of the task into the lists of their stages.
///
/// # Safety
///
/// The caller holds [`RUNNING`] and does not use the state of any stage.
unsafe fn link(task: &'static Task) {
    if task.linked.replace(true) {
        return;
    }
    for edge in task.requires {
        // SAFETY: Ensured by the caller. The edge is a static.
        unsafe {
            edge.stage
                .state()
                .required_by
                .push_back(NonNull::from(edge))
        };
    }
    for edge in task.entails {
        // SAFETY: Ensured by the caller.
        let stage = unsafe { edge.stage.state() };
        // SAFETY: The edge is a static.
        unsafe { stage.entailed_by.push_back(NonNull::from(edge)) };
        stage.pending += 1;
    }
}

/// Marks the tasks that entail the stage as wanted, and what they need.
///
/// # Safety
///
/// See [`link`]. All tasks are linked.
unsafe fn want_stage(stage: &'static Stage) {
    // A queue of wanted tasks whose required stages are not wanted yet, so
    // that every stage is only visited once.
    let mut queue = List::<Task>::new();
    let visit = |stage: &'static Stage, queue: &mut List<Task>| {
        // SAFETY: Ensured by the caller.
        let state = unsafe { stage.state() };
        if state.wanted {
            return;
        }
        state.wanted = true;
        for edge in state.entailed_by.iter() {
            if !edge.task.wanted.replace(true) {
                // SAFETY: Tasks are statics.
                unsafe { queue.push_back(NonNull::from(edge.task)) };
            }
        }
    };

    visit(stage, &mut queue);
    while let Some(task) = queue.pop_front() {
        // SAFETY: Tasks are statics.
        let task = unsafe { task.as_ref() };
        for edge in task.requires {
            visit(edge.stage, &mut queue);
        }
    }
}

/// Counts the stages the task requires that are not reached yet.
///
/// # Safety
///
/// See [`link`]. All tasks are linked.
unsafe fn count(task: &Task) {
    let unreached = task
        .requires
        .iter()
        // SAFETY: Ensured by the caller.
        .filter(|edge| unsafe { edge.stage.state() }.pending != 0)
        .count();
    task.unreached.set(unreached);
}

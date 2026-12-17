use core::sync::atomic::{AtomicUsize, Ordering};
use std::{boxed::Box, sync::Mutex, vec, vec::Vec};

use crate::{
    Configuration, ConfigureError, IrqPin, IrqSink, IrqStatus, PinOps, Polarity, Strategy,
    TriggerMode,
};

const EDGE: Configuration = Configuration {
    trigger: TriggerMode::Edge,
    polarity: Polarity::High,
};

const LEVEL: Configuration = Configuration {
    trigger: TriggerMode::Level,
    polarity: Polarity::Low,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Program(Configuration),
    Mask,
    Unmask,
    EndOfInterrupt,
}

/// A controller that records what is done to its pin.
struct Fake {
    strategy: Result<Strategy, ConfigureError>,
    events: Mutex<Vec<Event>>,
}

impl Fake {
    /// Returns a pin of a new controller, which programs it with `strategy`.
    fn pin(strategy: Result<Strategy, ConfigureError>) -> (&'static IrqPin, &'static Fake) {
        let fake = Box::leak(Box::new(Fake {
            strategy,
            events: Mutex::new(Vec::new()),
        }));
        (Box::leak(Box::new(IrqPin::new("fake", fake))), fake)
    }

    /// Returns the events since the last call.
    fn take(&self) -> Vec<Event> {
        core::mem::take(&mut self.events.lock().unwrap())
    }
}

impl PinOps for Fake {
    fn program(&self, configuration: Configuration) -> Result<Strategy, ConfigureError> {
        self.events
            .lock()
            .unwrap()
            .push(Event::Program(configuration));
        self.strategy
    }

    fn mask(&self) {
        self.events.lock().unwrap().push(Event::Mask);
    }

    fn unmask(&self) {
        self.events.lock().unwrap().push(Event::Unmask);
    }

    fn end_of_interrupt(&self) {
        self.events.lock().unwrap().push(Event::EndOfInterrupt);
    }
}

/// Returns a sink that answers with `status`, and how often it was called.
fn sink(status: IrqStatus) -> (&'static IrqSink, &'static AtomicUsize) {
    let calls: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    let handler = Box::leak(Box::new(move || {
        calls.fetch_add(1, Ordering::Relaxed);
        status
    }));
    (Box::leak(Box::new(IrqSink::new("sink", handler))), calls)
}

#[test]
fn configuring_programs_and_unmasks_once() {
    let (pin, fake) = Fake::pin(Ok(Strategy::MASKABLE | Strategy::END_OF_INTERRUPT));
    assert_eq!(pin.configure(LEVEL), Ok(()));
    assert_eq!(fake.take(), vec![Event::Program(LEVEL), Event::Unmask]);

    assert_eq!(pin.configure(LEVEL), Ok(()));
    assert_eq!(pin.configure(EDGE), Err(ConfigureError::Incompatible));
    assert_eq!(fake.take(), vec![]);
}

#[test]
fn pins_that_cannot_be_masked_are_not_unmasked() {
    let (pin, fake) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    assert_eq!(pin.configure(EDGE), Ok(()));
    assert_eq!(fake.take(), vec![Event::Program(EDGE)]);
}

#[test]
fn unsupported_configurations_leave_the_pin_unconfigured() {
    let (pin, fake) = Fake::pin(Err(ConfigureError::Unsupported));
    assert_eq!(pin.configure(LEVEL), Err(ConfigureError::Unsupported));
    // It is programmed again, as it is not configured.
    assert_eq!(pin.configure(EDGE), Err(ConfigureError::Unsupported));
    assert_eq!(
        fake.take(),
        vec![Event::Program(LEVEL), Event::Program(EDGE)]
    );
}

#[test]
fn all_sinks_handle_every_interrupt() {
    let (pin, fake) = Fake::pin(Ok(Strategy::MASKABLE | Strategy::END_OF_INTERRUPT));
    pin.configure(LEVEL).unwrap();
    let (acking, acking_calls) = sink(IrqStatus::Acked);
    let (nacking, nacking_calls) = sink(IrqStatus::Nacked);
    pin.attach(acking);
    pin.attach(nacking);
    fake.take();

    pin.raise();
    pin.raise();
    assert_eq!(acking_calls.load(Ordering::Relaxed), 2);
    assert_eq!(nacking_calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        fake.take(),
        vec![Event::EndOfInterrupt, Event::EndOfInterrupt]
    );
}

#[test]
fn pins_stall_until_a_sink_attaches() {
    let (pin, fake) = Fake::pin(Ok(Strategy::MASKABLE | Strategy::END_OF_INTERRUPT));
    pin.configure(LEVEL).unwrap();
    let (nacking, nacking_calls) = sink(IrqStatus::Nacked);
    pin.attach(nacking);
    fake.take();

    pin.raise();
    assert_eq!(fake.take(), vec![Event::Mask, Event::EndOfInterrupt]);
    // Raised before the mask took effect, which is only ended.
    pin.raise();
    assert_eq!(fake.take(), vec![Event::EndOfInterrupt]);
    assert_eq!(nacking_calls.load(Ordering::Relaxed), 1);

    let (acking, acking_calls) = sink(IrqStatus::Acked);
    pin.attach(acking);
    assert_eq!(fake.take(), vec![Event::Unmask]);
    pin.raise();
    assert_eq!(fake.take(), vec![Event::EndOfInterrupt]);
    assert_eq!(nacking_calls.load(Ordering::Relaxed), 2);
    assert_eq!(acking_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn pins_without_sinks_stall() {
    let (pin, fake) = Fake::pin(Ok(Strategy::MASKABLE | Strategy::END_OF_INTERRUPT));
    pin.configure(EDGE).unwrap();
    fake.take();

    pin.raise();
    assert_eq!(fake.take(), vec![Event::Mask, Event::EndOfInterrupt]);
}

#[test]
fn pins_that_cannot_be_masked_do_not_stall() {
    let (pin, fake) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    pin.configure(EDGE).unwrap();
    let (nacking, nacking_calls) = sink(IrqStatus::Nacked);
    pin.attach(nacking);
    fake.take();

    pin.raise();
    pin.raise();
    assert_eq!(nacking_calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        fake.take(),
        vec![Event::EndOfInterrupt, Event::EndOfInterrupt]
    );
}

#[test]
fn pins_without_end_of_interrupt_do_not_end_it() {
    let (pin, fake) = Fake::pin(Ok(Strategy::empty()));
    pin.configure(EDGE).unwrap();
    let (acking, acking_calls) = sink(IrqStatus::Acked);
    pin.attach(acking);
    fake.take();

    pin.raise();
    assert_eq!(acking_calls.load(Ordering::Relaxed), 1);
    assert_eq!(fake.take(), vec![]);
}

#[test]
fn detached_sinks_are_no_longer_called() {
    let (pin, _) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    pin.configure(EDGE).unwrap();
    let (first, first_calls) = sink(IrqStatus::Acked);
    let (second, second_calls) = sink(IrqStatus::Acked);
    pin.attach(first);
    pin.attach(second);

    first.detach();
    pin.raise();
    assert_eq!(first_calls.load(Ordering::Relaxed), 0);
    assert_eq!(second_calls.load(Ordering::Relaxed), 1);

    // It can be attached again, also to another pin.
    let (other, _) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    other.configure(EDGE).unwrap();
    other.attach(first);
    other.raise();
    assert_eq!(first_calls.load(Ordering::Relaxed), 1);
}

#[test]
#[should_panic = "already attached"]
fn sinks_cannot_be_attached_twice() {
    let (pin, _) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    let (other, _) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    let (sink, _) = sink(IrqStatus::Acked);
    pin.attach(sink);
    other.attach(sink);
}

#[test]
#[should_panic = "not attached"]
fn unattached_sinks_cannot_be_detached() {
    let (sink, _) = sink(IrqStatus::Acked);
    sink.detach();
}

#[test]
#[should_panic = "before it was configured"]
fn unconfigured_pins_cannot_be_raised() {
    let (pin, _) = Fake::pin(Ok(Strategy::END_OF_INTERRUPT));
    pin.raise();
}

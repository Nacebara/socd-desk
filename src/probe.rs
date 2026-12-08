//! The exercise validates key messages received by the foreground test view.
use crate::{engine::Mode, runtime::Edge};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Received {
    pub edge: Edge,
    pub from_socd: bool,
}

impl Received {
    const EMPTY: Self = Self::new(0, true, false);
    const fn new(scan: u8, up: bool, from_socd: bool) -> Self {
        Self {
            edge: Edge::new(scan, up),
            from_socd,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultState {
    #[default]
    Idle,
    Running,
    Passed,
    Mismatch,
    Interrupted,
}

#[derive(Default)]
pub struct Exercise {
    first: u8,
    second: u8,
    expected: [Received; 6],
    received: [Received; 6],
    len: usize,
    count: usize,
    pub result: ResultState,
}

impl Default for Received {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Exercise {
    pub fn start(&mut self, first: u8, second: u8, mode: Mode) -> bool {
        let native_down = Received::new(first, false, false);
        let native_up = Received::new(first, true, false);
        let release_first = Received::new(first, true, true);
        let restore_first = Received::new(first, false, true);
        let (expected, len) = match mode {
            Mode::Last => (
                [
                    native_down,
                    release_first,
                    Received::new(second, false, true),
                    Received::new(second, true, true),
                    restore_first,
                    native_up,
                ],
                6,
            ),
            Mode::Neutral => (
                [
                    native_down,
                    release_first,
                    restore_first,
                    native_up,
                    Received::EMPTY,
                    Received::EMPTY,
                ],
                4,
            ),
            Mode::Off => (
                [
                    native_down,
                    Received::new(second, false, false),
                    Received::new(second, true, false),
                    native_up,
                    Received::EMPTY,
                    Received::EMPTY,
                ],
                4,
            ),
        };
        *self = Self {
            first,
            second,
            expected,
            len,
            result: ResultState::Running,
            ..Self::default()
        };
        true
    }

    pub fn receive(&mut self, event: Received) {
        if self.result != ResultState::Running
            || ![self.first, self.second].contains(&event.edge.scan)
        {
            return;
        }
        let i = self.count;
        self.received[i] = event;
        self.count += 1;
        if self.expected[i] != event {
            self.result = ResultState::Mismatch;
        } else if self.count == self.len {
            self.result = ResultState::Passed;
        }
    }

    pub fn interrupt(&mut self) {
        if self.result == ResultState::Running {
            self.result = ResultState::Interrupted;
        }
    }

    pub fn expected(&self) -> &[Received] {
        &self.expected[..self.len]
    }
    pub fn received(&self) -> &[Received] {
        &self.received[..self.count]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_observed_replacements_pass() {
        let mut t = Exercise::default();
        assert!(t.start(32, 30, Mode::Last));
        t.receive(Received::new(32, false, false));
        t.receive(Received::new(32, true, false));
        assert_eq!(t.result, ResultState::Mismatch);
        t.start(32, 30, Mode::Last);
        for event in [
            Received::new(32, false, false),
            Received::new(32, true, true),
            Received::new(30, false, true),
            Received::new(30, true, true),
            Received::new(32, false, true),
            Received::new(32, true, false),
        ] {
            t.receive(event);
        }
        assert_eq!(t.result, ResultState::Passed);
        assert_eq!(t.received().len(), 6);
    }

    #[test]
    fn neutral_ignores_other_pairs_and_never_completes_after_interrupt() {
        let mut t = Exercise::default();
        assert!(t.start(17, 31, Mode::Off));
        for (scan, up) in [(17, false), (31, false), (31, true), (17, true)] {
            t.receive(Received::new(scan, up, false));
        }
        assert_eq!(t.result, ResultState::Passed);
        assert!(t.start(17, 31, Mode::Neutral));
        assert_eq!(t.expected().len(), 4);
        t.receive(Received::new(30, false, false));
        assert!(t.received().is_empty());
        t.receive(Received::new(17, false, false));
        t.interrupt();
        t.receive(Received::new(17, true, true));
        assert_eq!(t.result, ResultState::Interrupted);
        assert_eq!(t.received().len(), 1);
    }
}

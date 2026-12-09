//! Input-thread state. The model and acceptance by the OS are separate.
use crate::engine::{Mode, Pair, Plan};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub scan: u8,
    pub up: bool,
}
impl Edge {
    pub const EMPTY: Self = Self::new(0, true);
    pub const fn new(scan: u8, up: bool) -> Self {
        Self { scan, up }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Bindings {
    pub scans: [u8; 4],
    pub modes: [Mode; 2],
}
impl Default for Bindings {
    fn default() -> Self {
        Self {
            scans: [30, 32, 17, 31],
            modes: [Mode::Last; 2],
        }
    }
}

#[derive(Clone, Copy)]
pub struct Batch {
    pub edges: [Edge; 2],
    pub len: usize,
    pub possibly_down: u8,
}

pub enum Action {
    Pass,
    Suppress,
    Send(Batch),
}

#[derive(Default)]
pub struct State {
    pub bindings: Bindings,
    pairs: [Pair; 2],
    pub barrier: u8,
    debt: u128,
}

impl State {
    pub fn physical(&self) -> u8 {
        self.pairs[0].physical() | (self.pairs[1].physical() << 2)
    }
    pub fn has_debt(&self) -> bool {
        self.debt != 0
    }
    pub fn index(&self, scan: u32) -> Option<usize> {
        self.bindings
            .scans
            .iter()
            .position(|k| u32::from(*k) == scan)
    }

    pub fn edge(&mut self, index: usize, up: bool, armed: bool) -> Action {
        let bit = 1 << index;
        if up {
            self.barrier &= !bit;
        }
        let group = index / 2;
        let mode = self.bindings.modes[group];
        if mode == Mode::Off {
            return Action::Pass;
        }
        if !armed || self.barrier != 0 || self.has_debt() {
            if !up {
                self.barrier |= bit;
            }
            return Action::Pass;
        }
        let pair = &mut self.pairs[group];
        let old = pair.output(mode);
        match pair.next(index % 2, up, mode) {
            Plan::Pass => Action::Pass,
            Plan::Eat => Action::Suppress,
            Plan::Emit { release, press } => {
                let mut edges = [Edge::EMPTY; 2];
                let mut len = 0;
                for (bits, keyup) in [(release, true), (press, false)] {
                    if bits != 0 {
                        edges[len] = Edge::new(
                            self.bindings.scans[2 * group + bits.trailing_zeros() as usize],
                            keyup,
                        );
                        len += 1;
                    }
                }
                let possibly_down =
                    ((old | pair.output(mode)) << (2 * group)) | if up { 0 } else { bit };
                Action::Send(Batch {
                    edges,
                    len,
                    possibly_down,
                })
            }
        }
    }

    fn remember(&mut self, mask: u8) {
        for (i, scan) in self.bindings.scans.iter().enumerate() {
            if mask & (1 << i) != 0 {
                self.debt |= 1u128 << scan;
            }
        }
    }
    pub fn failed(&mut self, possibly_down: u8, held: u8) {
        self.remember(possibly_down);
        self.reset(held);
    }
    pub fn reset(&mut self, held: u8) {
        let a = self.pairs[0].reset(self.bindings.modes[0]);
        let b = self.pairs[1].reset(self.bindings.modes[1]);
        self.remember(a | (b << 2));
        self.set_held(held);
    }
    pub fn set_held(&mut self, held: u8) {
        let active = self
            .bindings
            .modes
            .iter()
            .enumerate()
            .fold(0, |mask, (i, mode)| {
                mask | if *mode == Mode::Off { 0 } else { 3 << (2 * i) }
            });
        self.barrier = held & active;
    }
    pub fn releases(&self, batch: &mut [Edge; 128]) -> usize {
        let mut bits = self.debt;
        let mut len = 0;
        while bits != 0 {
            batch[len] = Edge::new(bits.trailing_zeros() as u8, true);
            len += 1;
            bits &= bits - 1;
        }
        len
    }
    pub fn acknowledge(&mut self, batch: &[Edge], accepted: usize) {
        // A short result reports only a count. Keep uncertain key-ups safe to retry.
        if accepted == batch.len() {
            for edge in batch {
                self.debt &= !(1u128 << edge.scan);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
        hint::black_box,
    };

    struct Counting;
    thread_local! { static ALLOCS: Cell<Option<usize>> = const { Cell::new(None) }; }
    #[global_allocator]
    static ALLOCATOR: Counting = Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let _ = ALLOCS.try_with(|count| {
                if let Some(value) = count.get() {
                    count.set(Some(value + 1));
                }
            });
            System.alloc(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            System.dealloc(ptr, layout)
        }
    }

    #[test]
    fn zero_or_partial_replacement_clears_all_possibly_held_output() {
        for accepted in [0, 1] {
            let mut s = State::default();
            let Action::Pass = s.edge(2, false, true) else {
                panic!("W must pass")
            };
            let Action::Pass = s.edge(0, false, true) else {
                panic!("A must pass")
            };
            let Action::Send(replacement) = s.edge(1, false, true) else {
                panic!("swap required")
            };
            assert_eq!(
                // The two records are delivered as one ordered batch.
                replacement.edges,
                [Edge::new(30, true), Edge::new(32, false)]
            );
            assert_eq!(replacement.len, 2);
            // Model the output of the accepted prefix followed by fail-open D-down.
            let mut delivered = (1u128 << 17) | (1 << 30);
            for edge in &replacement.edges[..accepted] {
                if edge.up {
                    delivered &= !(1 << edge.scan);
                } else {
                    delivered |= 1 << edge.scan;
                }
            }
            delivered |= 1 << 32;
            s.failed(replacement.possibly_down, 7);
            assert_eq!(s.physical(), 0);
            let mut releases = [Edge::EMPTY; 128];
            let n = s.releases(&mut releases);
            assert_eq!(
                &releases[..n],
                &[
                    Edge::new(17, true),
                    Edge::new(30, true),
                    Edge::new(32, true)
                ]
            );
            s.acknowledge(&releases[..n], 1);
            assert!(s.has_debt());
            for edge in &releases[..n] {
                delivered &= !(1 << edge.scan);
            }
            s.acknowledge(&releases[..n], n);
            assert!(!s.has_debt());
            assert_eq!(delivered, 0);
        }
    }

    #[test]
    fn off_pair_does_not_block_active_pair() {
        let mut s = State::default();
        s.bindings.modes[1] = Mode::Off;
        s.set_held(4);
        assert!(matches!(s.edge(0, false, true), Action::Pass));
        assert!(matches!(s.edge(1, false, true), Action::Send(_)));
        assert_eq!(s.physical(), 3);
    }

    #[test]
    fn interleaved_axes_match_the_reference_for_every_mode_combination() {
        let modes = [Mode::Off, Mode::Last, Mode::Neutral];
        for horizontal in modes {
            for vertical in modes {
                let mut state = State::default();
                state.bindings.modes = [horizontal, vertical];
                let mut held = [Vec::new(), Vec::new()];
                let mut delivered = 0u8;
                let mut random = 0x6eed0e9du32;
                for _ in 0..10_000 {
                    random ^= random << 13;
                    random ^= random >> 17;
                    random ^= random << 5;
                    let index = ((random >> 1) & 3) as usize;
                    let up = random & 1 != 0;
                    let axis = &mut held[index / 2];
                    if up {
                        axis.retain(|&key| key != index);
                    } else if !axis.contains(&index) {
                        axis.push(index);
                    }

                    let mut deliver = |key: usize, released: bool| {
                        if released {
                            delivered &= !(1 << key);
                        } else {
                            delivered |= 1 << key;
                        }
                    };
                    match state.edge(index, up, true) {
                        Action::Pass => deliver(index, up),
                        Action::Suppress => {}
                        Action::Send(batch) => {
                            for edge in &batch.edges[..batch.len] {
                                deliver(state.index(u32::from(edge.scan)).unwrap(), edge.up);
                            }
                        }
                    }
                    let expected =
                        held.iter()
                            .zip(state.bindings.modes)
                            .fold(0, |mask, (keys, mode)| {
                                mask | match mode {
                                    Mode::Off => keys.iter().fold(0, |bits, key| bits | 1 << key),
                                    Mode::Neutral if keys.len() == 2 => 0,
                                    Mode::Last | Mode::Neutral => {
                                        keys.last().map_or(0, |key| 1 << key)
                                    }
                                }
                            });
                    assert_eq!(delivered, expected, "modes {horizontal:?}/{vertical:?}");
                }
            }
        }
    }

    #[test]
    fn physical_barrier_exits_after_release() {
        let mut s = State::default();
        s.set_held(1);
        assert!(matches!(s.edge(1, false, true), Action::Pass));
        assert!(matches!(s.edge(0, true, true), Action::Pass));
        assert!(matches!(s.edge(1, true, true), Action::Pass));
        assert_eq!(s.barrier, 0);
        assert_eq!(s.physical(), 0);
    }

    #[test]
    fn state_transition_uses_no_heap() {
        let mut s = State::default();
        ALLOCS.set(Some(0));
        for _ in 0..100_000 {
            black_box(s.index(57));
            for (i, up) in [
                (0, false),
                (0, false),
                (1, false),
                (1, false),
                (1, true),
                (0, true),
            ] {
                black_box(s.edge(black_box(i), black_box(up), true));
            }
        }
        assert_eq!(ALLOCS.replace(None), Some(0));
    }
}

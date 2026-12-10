//! Observer-side display projection, independent of the low-level hook.
//! Only the four bindings are represented. No event history is stored.
use crate::{
    engine::{Mode, Pair},
    runtime::Bindings,
};
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};
pub const CHANGED: u32 = WM_APP + 66;
#[derive(Clone, Copy)]
struct Subscription {
    epoch: u64,
    window: isize,
    bindings: Bindings,
}
struct Shared {
    epoch: u64,
    target: Option<Subscription>,
    value: (u8, u8),
    displayed: (u8, u8),
    posted: bool,
}
impl Shared {
    const fn new() -> Self {
        Self {
            epoch: 0,
            target: None,
            value: (0, 0),
            displayed: (0, 0),
            posted: false,
        }
    }

    fn subscribe(&mut self, window: isize, bindings: Bindings) {
        self.epoch = self.epoch.wrapping_add(1);
        self.target = (window != 0).then_some(Subscription {
            epoch: self.epoch,
            window,
            bindings,
        });
        self.value = (0, 0);
        self.displayed = (0, 0);
        self.posted = false;
    }

    fn publish(&mut self, source: Subscription, value: (u8, u8)) -> bool {
        if self.epoch != source.epoch {
            return false;
        }
        self.value = value;
        if self.posted || self.displayed == value {
            return false;
        }
        self.posted = true;
        true
    }

    fn read(&mut self) -> (u8, u8) {
        self.posted = false;
        self.displayed = self.value;
        self.value
    }
}

static SHARED: Mutex<Shared> = Mutex::new(Shared::new());

pub fn subscribe(h: HWND, bindings: Bindings) {
    SHARED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .subscribe(h as isize, bindings);
}
pub fn value() -> (u8, u8) {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner).read()
}
#[derive(Default)]
pub struct Preview {
    epoch: u64,
    devices: BTreeMap<usize, u8>,
    pairs: [Pair; 2],
}
impl Preview {
    pub fn event(&mut self, device: usize, edge: u64, topology: bool) {
        let Some(source) = SHARED.lock().unwrap_or_else(PoisonError::into_inner).target else {
            return;
        };
        if topology || self.epoch != source.epoch {
            self.devices.clear();
            self.pairs = [Pair::default(); 2];
            self.epoch = source.epoch;
        }
        if !topology {
            let flags = (edge >> 16) as u16;
            if flags & 6 != 0 {
                return;
            }
            let scan = edge as u16;
            let Some(i) = source
                .bindings
                .scans
                .iter()
                .position(|&s| u16::from(s) == scan)
            else {
                return;
            };
            let bit = 1 << i;
            let before = self.devices.values().any(|b| b & bit != 0);
            if flags & 1 != 0 {
                if let Some(b) = self.devices.get_mut(&device) {
                    *b &= !bit;
                    if *b == 0 {
                        self.devices.remove(&device);
                    }
                }
            } else {
                *self.devices.entry(device).or_default() |= bit
            }
            let after = self.devices.values().any(|b| b & bit != 0);
            if before != after {
                self.pairs[i / 2].next(i % 2, !after, Mode::Last);
            }
        }
        let physical = self.devices.values().fold(0, |bits, k| bits | k);
        let mut logical = 0;
        for (i, pair) in self.pairs.iter().enumerate() {
            let mode = source.bindings.modes[i];
            logical |= if mode == Mode::Off {
                physical & (3 << (2 * i))
            } else {
                pair.output(mode) << (2 * i)
            };
        }
        let notify = SHARED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .publish(source, (physical, logical));
        if notify && unsafe { PostMessageW(source.window as HWND, CHANGED, 0, 0) } == 0 {
            let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
            if shared.epoch == source.epoch {
                shared.posted = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_subscription_cannot_publish_into_reused_window() {
        let mut state = Shared::new();
        let original = Bindings::default();
        let mut changed = original;
        changed.scans[0] = 45;
        state.subscribe(1, original);
        let old = state.target.unwrap();
        state.subscribe(1, changed);
        assert!(!state.publish(old, (1, 1)));
        assert_eq!(state.value, (0, 0));
        let current = state.target.unwrap();
        assert!(state.publish(current, (2, 2)));
        assert!(!state.publish(current, (3, 2)));
        assert_eq!(state.read(), (3, 2));
        assert!(!state.publish(current, (3, 2)));
        assert!(state.publish(current, (0, 0)));
        state.posted = false; // The window did not receive the first notification.
        assert!(state.publish(current, (0, 0)));
    }
}

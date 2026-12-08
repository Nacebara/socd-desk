//! Observer-side display projection. Never blocks, queries or calls the LL hook.
//! Only the four bindings are represented. No event history is stored.
use crate::{
    engine::{Mode, Pair},
    runtime::Bindings,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::*};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};
pub const CHANGED: u32 = WM_APP + 66;
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static CONFIG: AtomicU64 = AtomicU64::new(0);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static VALUE: AtomicU32 = AtomicU32::new(0);
static POSTED: AtomicBool = AtomicBool::new(false);
pub fn subscribe(h: HWND, b: Bindings) {
    let packed = b
        .scans
        .iter()
        .enumerate()
        .fold(0u64, |n, (i, k)| n | (u64::from(*k) << (8 * i)))
        | ((b.modes[0] as u64) << 32)
        | ((b.modes[1] as u64) << 34);
    WINDOW.store(0, Release);
    CONFIG.store(packed, Release);
    VALUE.store(0, Release);
    POSTED.store(false, Release);
    EPOCH.fetch_add(1, AcqRel);
    WINDOW.store(h as isize, Release);
}
pub fn value() -> (u8, u8) {
    POSTED.store(false, Release);
    let n = VALUE.load(Acquire);
    (n as u8, (n >> 8) as u8)
}
#[derive(Default)]
pub struct Preview {
    epoch: u64,
    devices: BTreeMap<usize, u8>,
    pairs: [Pair; 2],
}
impl Preview {
    pub fn event(&mut self, device: usize, edge: u64, topology: bool) {
        let h = WINDOW.load(Acquire);
        if h == 0 {
            return;
        }
        let epoch = EPOCH.load(Acquire);
        if topology || self.epoch != epoch {
            self.devices.clear();
            self.pairs = [Pair::default(); 2];
            self.epoch = epoch;
        }
        let cfg = CONFIG.load(Acquire);
        if !topology {
            let flags = (edge >> 16) as u16;
            if flags & 6 != 0 {
                return;
            }
            let scan = edge as u16;
            let Some(i) = (0..4).find(|i| ((cfg >> (8 * i)) & 255) as u16 == scan) else {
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
            let mode = Mode::from_value(((cfg >> (32 + 2 * i)) & 3) as u16).unwrap_or(Mode::Off);
            logical |= if mode == Mode::Off {
                physical & (3 << (2 * i))
            } else {
                pair.output(mode) << (2 * i)
            };
        }
        let value = u32::from(physical) | (u32::from(logical) << 8);
        if WINDOW.load(Acquire) == h
            && EPOCH.load(Acquire) == epoch
            && VALUE.swap(value, AcqRel) != value
            && !POSTED.swap(true, AcqRel)
            && unsafe { PostMessageW(h as HWND, CHANGED, 0, 0) } == 0
        {
            POSTED.store(false, Release);
        }
    }
}

//! Owns Win32 input policy, keyboard hook and delivery on one message-loop thread.
use super::{
    inspect, module,
    monitor::{Monitor, Topology, RAW_DEVICE, RAW_KEY},
    own_level, qpc, wide,
};
use crate::{
    config::{Config, Scope},
    engine::Mode,
    runtime::{Action, Bindings, Edge, State},
};
use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering::*},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::{CompareStringOrdinal, CSTR_EQUAL},
    System::{
        RemoteDesktop::*, StationsAndDesktops::*, SystemInformation::GetTickCount, Threading::*,
    },
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const _: () = assert!(size_of::<KBDLLHOOKSTRUCT>() == 24);
const _: () = assert!(std::mem::offset_of!(KBDLLHOOKSTRUCT, dwExtraInfo) == 16);
const _: () = assert!(size_of::<INPUT>() == 40);

const APPLY: u32 = WM_APP + 10;
pub(super) const RECONCILE: u32 = WM_APP + 11;
const STOP: u32 = WM_APP + 12;
pub const STATUS_EVENT: u32 = WM_APP + 13;
const TIMER_HEALTH: usize = 1;
const TIMER_RETRY: usize = 2;
pub const OWN: usize = 0x5344434F;
pub const FIXTURE: usize = 0x53444346;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Status {
    Starting,
    Active,
    Off,
    Outside,
    Settings,
    Privilege,
    Desktop,
    NoKeyboard,
    Multiple,
    SharedKey,
    Monitoring,
    Held,
    Delivery,
    Hook,
    PairsOff,
    Remote,
    AwaitingInput,
}
impl Status {
    pub fn current() -> Self {
        const STATES: [Status; 17] = [
            Status::Starting,
            Status::Active,
            Status::Off,
            Status::Outside,
            Status::Settings,
            Status::Privilege,
            Status::Desktop,
            Status::NoKeyboard,
            Status::Multiple,
            Status::SharedKey,
            Status::Monitoring,
            Status::Held,
            Status::Delivery,
            Status::Hook,
            Status::PairsOff,
            Status::Remote,
            Status::AwaitingInput,
        ];
        STATES[STATUS.load(Acquire) as usize]
    }
}

static STATUS: AtomicU32 = AtomicU32::new(Status::Starting as u32);
static GENERATION: AtomicU64 = AtomicU64::new(0);
pub static KEYBOARDS: AtomicU32 = AtomicU32::new(0);
pub static RESETS: AtomicU64 = AtomicU64::new(0);
pub static INSTALLS: AtomicU64 = AtomicU64::new(0);
pub static DELIVERY_ERRORS: AtomicU64 = AtomicU64::new(0);
pub static FIXTURE_SEEN: AtomicU64 = AtomicU64::new(0);
pub static FIXTURE_LAST_FLAGS: AtomicU32 = AtomicU32::new(0);
pub static FIXTURE_LAST_MARKER: AtomicU64 = AtomicU64::new(0);
thread_local! { static FIXTURE_THREAD: Cell<bool> = const { Cell::new(false) }; }
pub static FIXTURE_SAMPLE: AtomicU64 = AtomicU64::new(0);
pub static FIXTURE_DURATION: AtomicI64 = AtomicI64::new(0);
const SAMPLE_CAPACITY: usize = 512;
static SAMPLE_INDEX: AtomicU64 = AtomicU64::new(0);
static SAMPLES: [AtomicI64; SAMPLE_CAPACITY] = [const { AtomicI64::new(0) }; SAMPLE_CAPACITY];

pub fn diagnostic_samples() -> Vec<i64> {
    let end = SAMPLE_INDEX.load(Acquire);
    let begin = end.saturating_sub(SAMPLE_CAPACITY as u64);
    let values = (begin..end)
        .map(|i| SAMPLES[i as usize % SAMPLE_CAPACITY].load(Relaxed))
        .collect();
    if SAMPLE_INDEX.load(Acquire) == end {
        values
    } else {
        Vec::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Home,
    Settings,
    Check,
}

struct Profile {
    bindings: Bindings,
    scope: Scope,
    apps: Vec<Vec<u16>>,
    enabled: bool,
    diagnostics: bool,
    strict_keyboard: bool,
    surface: Surface,
    generation: u64,
}
impl Profile {
    fn new(cfg: &Config, surface: Surface, generation: u64) -> Self {
        Self {
            bindings: cfg.bindings,
            scope: cfg.scope,
            apps: cfg
                .apps
                .iter()
                .map(|p| p.replace('/', "\\").encode_utf16().collect())
                .collect(),
            enabled: cfg.enabled,
            diagnostics: cfg.diagnostics,
            strict_keyboard: cfg.strict_keyboard,
            surface,
            generation,
        }
    }

    fn in_scope(&self, check_window: bool, path: Option<&[u16]>) -> bool {
        check_window
            || self.scope == Scope::Everywhere
            || path.is_some_and(|path| {
                self.apps.iter().any(|entry| unsafe {
                    CompareStringOrdinal(
                        path.as_ptr(),
                        path.len() as i32,
                        entry.as_ptr(),
                        entry.len() as i32,
                        1,
                    ) == CSTR_EQUAL
                })
            })
    }
}

pub struct Worker {
    window: HWND,
    thread_id: u32,
    tx: mpsc::Sender<Profile>,
    thread: Option<JoinHandle<bool>>,
    monitor: Option<Monitor>,
}
impl Worker {
    pub fn start(cfg: &Config, notify: HWND, fixture: bool) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready, result) = mpsc::channel();
        let profile = Profile::new(cfg, Surface::Home, GENERATION.fetch_add(1, AcqRel) + 1);
        let ui = notify as isize;
        STATUS.store(Status::Starting as u32, Release);
        KEYBOARDS.store(0, Relaxed);
        let thread = thread::Builder::new()
            .name("socd-input".into())
            .spawn(move || unsafe { worker_main(profile, rx, ready, ui as HWND, fixture) })
            .ok()?;
        let (window, thread_id) = result.recv().ok()?;
        let window = window as HWND;
        let monitor = if fixture {
            None
        } else {
            Monitor::start(window)
        };
        Some(Self {
            window,
            thread_id,
            tx,
            thread: Some(thread),
            monitor,
        })
    }

    pub fn restart_observer_if_needed(&mut self) {
        if self.monitor.as_mut().is_none_or(|m| !m.running()) {
            self.monitor.take();
            self.monitor = Monitor::start(self.window);
        }
    }

    pub fn apply(&self, cfg: &Config, surface: Surface) {
        let generation = GENERATION.fetch_add(1, AcqRel) + 1;
        if self.tx.send(Profile::new(cfg, surface, generation)).is_ok() {
            unsafe {
                PostMessageW(self.window, APPLY, 0, 0);
            }
        }
    }

    pub fn stop(&mut self) -> bool {
        let Some(thread) = self.thread.take() else {
            return true;
        };
        GENERATION.fetch_add(1, AcqRel);
        unsafe {
            if PostMessageW(self.window, STOP, 0, 0) == 0 {
                PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
            }
        }
        let flushed = thread.join().unwrap_or(false);
        self.monitor.take();
        flushed
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct Health {
    raw_epoch: Option<u64>,
    confirmation: Option<(u64, u32)>,
}
impl Health {
    fn raw(&mut self, epoch: u64, message_time: u32) -> (bool, bool) {
        let repeated_epoch = self.raw_epoch == Some(epoch);
        self.raw_epoch = Some(epoch);
        let missing = self.confirmation.is_some_and(|(previous, watermark)| {
            epoch == previous && (message_time.wrapping_sub(watermark) as i32) > 0
        });
        (
            repeated_epoch
                && self
                    .confirmation
                    .is_none_or(|(previous, _)| previous != epoch),
            missing,
        )
    }

    fn settle(&mut self, epoch: u64, now: u32) {
        self.confirmation = (self.raw_epoch == Some(epoch)).then_some((epoch, now));
    }
}

struct Context {
    window: HWND,
    notify: HWND,
    profile: Profile,
    rx: mpsc::Receiver<Profile>,
    input: State,
    hook: HHOOK,
    hook_seen: bool,
    hook_unresponsive: bool,
    target: HWND,
    policy: Status,
    topology: Topology,
    wts_ok: bool,
    focus_ok: bool,
    desktop_ok: bool,
    raw_ok: bool,
    session: bool,
    suspended: bool,
    desktop: bool,
    can_send: bool,
    fault: bool,
    stale: bool,
    observed: u8,
    raw_held: u8,
    raw_up: u8,
    sources: SourceKeys,
    epoch: u64,
    health: Health,
    health_pending: bool,
    retry_pending: bool,
    own_level: Option<u32>,
    fixture: bool,
}
thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
    static IN_CALLBACK: Cell<bool> = const { Cell::new(false) };
}

// Only the installing thread can access this state. SendInput and the next
// hook run outside the borrow because either call can re-enter Win32.
fn with_context<R>(f: impl FnOnce(&mut Context) -> R) -> Option<R> {
    CONTEXT.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

impl Context {
    fn effective(&self) -> Status {
        if self.policy != Status::Active {
            return self.policy;
        }
        if self.fault || self.input.has_debt() {
            return Status::Delivery;
        }
        if self.input.barrier != 0 {
            return Status::Held;
        }
        if self.hook.is_null() || self.stale || self.hook_unresponsive {
            return Status::Hook;
        }
        if !self.fixture && !self.hook_seen {
            return Status::AwaitingInput;
        }
        Status::Active
    }

    fn announce(&self) {
        let status = self.effective() as u32;
        if STATUS.swap(status, AcqRel) != status && !self.notify.is_null() {
            unsafe {
                PostMessageW(self.notify, STATUS_EVENT, 0, 0);
            }
        }
    }

    fn retry_later(&mut self) {
        if !self.retry_pending && self.can_send {
            self.retry_pending = unsafe { SetTimer(self.window, TIMER_RETRY, 600, None) } != 0;
        }
    }

    fn health_later(&mut self) {
        if !self.health_pending {
            self.health_pending = unsafe { SetTimer(self.window, TIMER_HEALTH, 45, None) } != 0;
        }
    }
}

unsafe fn input_desktop() -> bool {
    let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
    if desktop.is_null() {
        return false;
    }
    let thread = GetThreadDesktop(GetCurrentThreadId());
    let mut a = [0u16; 128];
    let mut b = [0u16; 128];
    let mut len = 0;
    let bytes = size_of::<[u16; 128]>() as u32;
    let result =
        GetUserObjectInformationW(desktop, UOI_NAME, a.as_mut_ptr().cast(), bytes, &mut len) != 0
            && GetUserObjectInformationW(thread, UOI_NAME, b.as_mut_ptr().cast(), bytes, &mut len)
                != 0
            && a == b;
    CloseDesktop(desktop);
    result
}

pub unsafe fn current_down(bindings: Bindings, foreground: HWND) -> u8 {
    let layout = GetKeyboardLayout(GetWindowThreadProcessId(foreground, null_mut()));
    bindings
        .scans
        .iter()
        .enumerate()
        .fold(0, |mask, (i, scan)| {
            let vk = MapVirtualKeyExW(u32::from(*scan), MAPVK_VSC_TO_VK_EX, layout);
            if vk != 0 && GetAsyncKeyState(vk as i32) < 0 {
                mask | (1 << i)
            } else {
                mask
            }
        })
}

unsafe fn send_batch<const N: usize>(edges: &[Edge], marker: usize) -> usize {
    if edges.is_empty() || edges.len() > N {
        return 0;
    }
    let mut inputs = [INPUT::default(); N];
    for (input, edge) in inputs.iter_mut().zip(edges) {
        *input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wScan: u16::from(edge.scan),
                    dwFlags: KEYEVENTF_SCANCODE | if edge.up { KEYEVENTF_KEYUP } else { 0 },
                    dwExtraInfo: marker,
                    ..Default::default()
                },
            },
        };
    }
    SendInput(
        edges.len() as u32,
        inputs.as_ptr(),
        size_of::<INPUT>() as i32,
    ) as usize
}
pub unsafe fn stimulus(edge: Edge, marker: usize) -> bool {
    send_batch::<1>(&[edge], marker) == 1
}

unsafe fn flush() -> bool {
    let mut batch = [Edge::EMPTY; 128];
    let Some(len) = with_context(|c| {
        if c.can_send {
            c.input.releases(&mut batch)
        } else if c.input.has_debt() {
            usize::MAX
        } else {
            0
        }
    }) else {
        return false;
    };
    if len == usize::MAX {
        return false;
    }
    if len == 0 {
        return true;
    }
    let sent = send_batch::<128>(&batch[..len], OWN);
    with_context(|c| {
        c.input.acknowledge(&batch[..len], sent);
        if sent != len {
            c.retry_later();
        }
    });
    sent == len
}

unsafe fn refresh(force: bool, replace: bool) {
    let outdated = with_context(|c| {
        let foreground = GetForegroundWindow();
        let desktop = c.session && !c.suspended && input_desktop();
        let mut pid = 0;
        GetWindowThreadProcessId(foreground, &mut pid);
        let own = pid == GetCurrentProcessId();
        let check_window = own && c.surface() == Surface::Check && foreground == c.notify;
        let wants_path = c.profile.scope == Scope::Selected && !c.profile.apps.is_empty()
            && c.profile.enabled && !check_window;
        let (level, path) = if desktop && pid != 0 {
            if own && !wants_path { (c.own_level, None) } else { inspect(pid, wants_path) }
        } else { (None, None) };
        let same_integrity = matches!((c.own_level, level), (Some(own), Some(other)) if own >= other) || (c.fixture && own);
        let in_scope = c.profile.in_scope(check_window, path.as_deref());
        // A release can be missed across a desktop boundary, and remapping
        // changes the meaning of the four physical bit positions.
        if desktop != c.desktop || c.input.bindings != c.profile.bindings {
            c.sources = SourceKeys::default();
        }
        let (topology_status,count) = keyboard_policy(&c.topology, c.profile.strict_keyboard, c.sources.overlap);
        let previous_count = KEYBOARDS.swap(count, AcqRel);
        let monitoring = c.fixture || (c.raw_ok && c.wts_ok && c.focus_ok && c.desktop_ok);
        let remote = GetSystemMetrics(SM_REMOTESESSION) != 0;
        let policy = if !c.profile.enabled { Status::Off }
            else if c.profile.bindings.modes == [Mode::Off;2] { Status::PairsOff }
            else if !desktop { Status::Desktop }
            else if pid == 0 { Status::Outside }
            else if own && c.surface() == Surface::Settings { Status::Settings }
            else if !in_scope { Status::Outside }
            else if !same_integrity { Status::Privilege }
            else if !c.fixture && remote { Status::Remote }
            else if !monitoring { Status::Monitoring }
            else if c.fixture { Status::Active }
            else { topology_status };
        let changed = force || replace || c.stale || c.target != foreground || c.policy != policy || c.desktop != desktop;
        let remap = c.input.bindings != c.profile.bindings;
        c.target = foreground;
        c.desktop = desktop;
        c.can_send = desktop && same_integrity;
        c.policy = policy;
        let raw_break = c.raw_up & !c.raw_held;
        let held = if c.fixture && c.hook.is_null() && desktop {
            // The synthetic fixture has no physical Raw Input observations while disabled.
            current_down(c.input.bindings, foreground)
        } else {
            (c.observed | c.raw_held | c.input.physical() | c.input.barrier) & !raw_break
        };
        if changed || remap {
            c.observed &= !raw_break;
            c.input.reset(held);
            RESETS.fetch_add(1, Relaxed);
            c.stale = false;
        }
        if previous_count != count && !c.notify.is_null() {
            PostMessageW(c.notify, STATUS_EVENT, 0, 0);
        }
        (changed || remap).then_some((held, raw_break, remap))
    }).flatten();

    flush();

    if let Some((held, raw_break, remap)) = outdated {
        with_context(|c| {
            let mut known = held;
            if remap {
                let previous = c.input.bindings;
                let next = c.profile.bindings;
                known = next.scans.iter().enumerate().fold(0, |mask, (i, scan)| {
                    if previous
                        .scans
                        .iter()
                        .position(|old| old == scan)
                        .is_some_and(|k| held & (1 << k) != 0)
                    {
                        mask | (1 << i)
                    } else {
                        mask
                    }
                });
                c.input.bindings = next;
                c.observed = known;
                c.raw_held = 0;
                c.raw_up = 0;
                c.sources = SourceKeys::default();
            }
            if c.desktop {
                let mask = if remap { 0 } else { raw_break };
                known |= current_down(c.input.bindings, c.target) & !mask;
            }
            c.input.set_held(known);
        });
    }

    let (old, install) = with_context(|c| {
        let wanted = c.profile.enabled
            && c.profile.bindings.modes != [Mode::Off; 2]
            && c.desktop
            && (c.focus_ok || c.fixture)
            && (c.fixture
                || matches!(c.topology, Topology::Single(_))
                || (!c.profile.strict_keyboard && matches!(c.topology, Topology::Ambiguous(_))));
        let remove = !c.hook.is_null() && (replace || !wanted);
        let old = if remove {
            std::mem::replace(&mut c.hook, null_mut())
        } else {
            null_mut()
        };
        (old, wanted && c.hook.is_null())
    })
    .unwrap_or((null_mut(), false));

    if !old.is_null()
        && UnhookWindowsHookEx(old) == 0
        && GetLastError() != ERROR_INVALID_HOOK_HANDLE
    {
        with_context(|c| {
            c.hook = old;
            c.stale = true;
            c.retry_later();
            c.announce();
        });
        return;
    }
    if install {
        INSTALLS.fetch_add(1, Relaxed);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module(), 0);
        with_context(|c| {
            c.hook = hook;
            c.hook_seen = false;
            c.health = Health::default();
            if hook.is_null() {
                c.retry_later();
            } else {
                let held = c.input.barrier | (current_down(c.input.bindings, c.target) & !c.raw_up);
                c.input.set_held(held);
            }
        });
    }
    with_context(|c| c.announce());
}

impl Context {
    fn surface(&self) -> Surface {
        self.profile.surface
    }
}

unsafe extern "system" fn keyboard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 || lp == 0 {
        return CallNextHookEx(null_mut(), code, wp, lp);
    }
    // Windows owns the structure while HC_ACTION is in progress.
    let key = &*(lp as *const KBDLLHOOKSTRUCT);
    if FIXTURE_THREAD.get() {
        FIXTURE_LAST_FLAGS.store(key.flags, Relaxed);
        FIXTURE_LAST_MARKER.store(key.dwExtraInfo as u64, Relaxed);
        FIXTURE_SEEN.fetch_add(1, Release);
    }
    let injected = key.flags & LLKHF_INJECTED != 0;
    if injected && key.dwExtraInfo != FIXTURE {
        return CallNextHookEx(null_mut(), code, wp, lp);
    }
    if IN_CALLBACK.replace(true) {
        return CallNextHookEx(null_mut(), code, wp, lp);
    }

    let (action, measure, start, bench) = with_context(|c| {
        let bench = c.fixture && injected && key.dwExtraInfo == FIXTURE;
        if injected && !bench {
            return (Action::Pass, false, 0, false);
        }
        let measure = c.profile.diagnostics || bench;
        let start = if measure { qpc() } else { 0 };
        if !injected {
            c.epoch = c.epoch.wrapping_add(1);
            if !c.hook_seen {
                c.hook_seen = true;
                c.hook_unresponsive = false;
                c.announce();
            }
        }
        if key.flags & LLKHF_EXTENDED != 0 {
            return (Action::Pass, measure, start, bench);
        }
        let Some(index) = c.input.index(key.scanCode) else {
            return (Action::Pass, measure, start, bench);
        };
        let bit = 1 << index;
        let up = key.flags & LLKHF_UP != 0;
        if up {
            c.observed &= !bit;
        } else {
            c.observed |= bit;
            c.raw_up &= !bit;
        }
        let armed = c.policy == Status::Active
            && !c.input.has_debt()
            && !c.fault
            && !c.stale
            && !c.hook.is_null()
            && c.profile.generation == GENERATION.load(Acquire);
        if armed && GetForegroundWindow() != c.target {
            c.stale = true;
            PostMessageW(c.window, RECONCILE, 0, 0);
            return (Action::Pass, measure, start, bench);
        }
        let previous = c.input.barrier;
        let action = c.input.edge(index, up, armed);
        if previous != c.input.barrier && (previous == 0 || c.input.barrier == 0) {
            c.announce();
        }
        (action, measure, start, bench)
    })
    .unwrap_or((Action::Pass, false, 0, false));

    let block = match action {
        Action::Pass => false,
        Action::Suppress => true,
        Action::Send(batch) => {
            let accepted = send_batch::<2>(&batch.edges[..batch.len], OWN);
            if accepted == batch.len {
                true
            } else {
                DELIVERY_ERRORS.fetch_add(1, Relaxed);
                with_context(|c| {
                    c.fault = true;
                    c.input.failed(batch.possibly_down, c.observed | c.raw_held);
                    RESETS.fetch_add(1, Relaxed);
                    c.announce();
                    PostMessageW(c.window, RECONCILE, 0, 0);
                });
                false
            }
        }
    };
    let result = if block {
        1
    } else {
        CallNextHookEx(null_mut(), code, wp, lp)
    };
    if measure {
        let duration = qpc() - start;
        if bench {
            FIXTURE_DURATION.store(duration, Relaxed);
            FIXTURE_SAMPLE.fetch_add(1, Release);
        } else {
            let i = SAMPLE_INDEX.load(Relaxed);
            SAMPLES[i as usize % SAMPLE_CAPACITY].store(duration, Relaxed);
            SAMPLE_INDEX.store(i.wrapping_add(1), Release);
        }
    }
    IN_CALLBACK.set(false);
    result
}

// Observed outside the hook. Entries exist only for devices holding a bound key.
// Repeats from one device are idempotent. A duplicate on another device is
// ambiguous to the hook; pass through until all observed pair keys are up.
#[derive(Default)]
struct SourceKeys {
    down: std::collections::BTreeMap<usize, u8>,
    overlap: bool,
}

impl SourceKeys {
    fn edge(&mut self, device: usize, bit: u8, up: bool) -> u8 {
        if up {
            if let Some(keys) = self.down.get_mut(&device) {
                *keys &= !bit;
                if *keys == 0 {
                    self.down.remove(&device);
                }
            }
        } else {
            *self.down.entry(device).or_default() |= bit;
        }
        let mut held = 0;
        for keys in self.down.values().copied() {
            self.overlap |= held & keys != 0;
            held |= keys;
        }
        self.overlap &= held != 0;
        held
    }
}

fn keyboard_policy(topology: &Topology, strict: bool, overlap: bool) -> (Status, u32) {
    match *topology {
        Topology::Unknown => (Status::Monitoring, 0),
        Topology::Empty => (Status::NoKeyboard, 0),
        Topology::Single(_) => (Status::Active, 1),
        Topology::Ambiguous(n) if strict => (Status::Multiple, n),
        Topology::Ambiguous(n) if overlap => (Status::SharedKey, n),
        Topology::Ambiguous(n) => (Status::Active, n),
    }
}

unsafe fn raw_key(device: usize, event: usize) {
    let time = (event >> 32) as u32;
    let flags = (event >> 16) as u16;
    let scan = event as u16;
    let mut missing = false;
    let mut scope_changed = false;
    let known = with_context(|c| {
        if c.fixture || !c.desktop {
            return true;
        }
        if let Topology::Single(h) = c.topology {
            if h != device {
                return false;
            }
        } else if c.profile.strict_keyboard || !matches!(c.topology, Topology::Ambiguous(_)) {
            return true;
        }
        if !c.hook.is_null() {
            let (settle, removed) = c.health.raw(c.epoch, time);
            missing = removed;
            if settle {
                c.health_later();
            }
        }
        if flags & (RI_KEY_E0 | RI_KEY_E1) as u16 == 0 {
            if let Some(i) = c.input.index(u32::from(scan)) {
                let bit = 1 << i;
                let up = flags & RI_KEY_BREAK as u16 != 0;
                let was_overlap = c.sources.overlap;
                if matches!(c.topology, Topology::Ambiguous(_)) {
                    if c.input.bindings.modes[i / 2] == Mode::Off {
                        return true;
                    }
                    c.raw_held = c.sources.edge(device, bit, up);
                    scope_changed = c.sources.overlap != was_overlap;
                } else if up {
                    c.raw_held &= !bit;
                } else {
                    c.raw_held |= bit;
                }
                if c.raw_held & bit == 0 {
                    c.raw_up |= bit;
                    if (c.observed | c.input.physical() | c.input.barrier) & bit != 0 {
                        c.health_later();
                    }
                } else {
                    c.raw_up &= !bit;
                }
            }
        }
        true
    })
    .unwrap_or(true);
    if !known {
        with_context(|c| {
            c.topology = Topology::Unknown;
        });
        refresh(true, false);
    } else if missing {
        with_context(|c| {
            c.hook_unresponsive = true;
            c.announce();
        });
        refresh(true, true);
    } else if scope_changed {
        refresh(true, false);
    }
}

unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    event: u32,
    foreground: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(window) = with_context(|c| c.window) {
        PostMessageW(
            window,
            RECONCILE,
            usize::from(event == EVENT_SYSTEM_DESKTOPSWITCH),
            foreground as LPARAM,
        );
    }
}

unsafe extern "system" fn window_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        RAW_KEY => {
            raw_key(l as usize, w);
            return 0;
        }
        RAW_DEVICE => {
            let changed = with_context(|c| {
                let next = match w {
                    1 => Topology::Empty,
                    2 if l != 0 => Topology::Single(l as usize),
                    3 if l > 1 => Topology::Ambiguous(l as u32),
                    _ => Topology::Unknown,
                };
                c.raw_ok = next != Topology::Unknown;
                // A notification can replace one keyboard while the count stays equal.
                let changed = next != c.topology || matches!(next, Topology::Ambiguous(_));
                c.topology = next;
                if changed {
                    c.input.reset(0);
                    c.sources = SourceKeys::default();
                    c.raw_held = 0;
                    c.raw_up = 0;
                    c.observed = 0;
                }
                changed
            })
            .unwrap_or(false);
            if changed {
                refresh(true, false);
            }
            return 0;
        }
        WM_WTSSESSION_CHANGE => {
            match w as u32 {
                WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                    with_context(|c| c.session = false);
                }
                WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                    with_context(|c| c.session = true);
                }
                _ => return 0,
            }
            refresh(true, true);
            return 0;
        }
        WM_POWERBROADCAST => {
            match w as u32 {
                PBT_APMSUSPEND => {
                    with_context(|c| c.suspended = true);
                }
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                    with_context(|c| c.suspended = false);
                }
                _ => return 1,
            }
            refresh(true, true);
            return 1;
        }
        APPLY => {
            let changed = with_context(|c| {
                let mut changed = false;
                for profile in c.rx.try_iter() {
                    if !c.profile.enabled && profile.enabled {
                        c.fault = false;
                    }
                    if c.profile.strict_keyboard != profile.strict_keyboard {
                        c.sources = SourceKeys::default();
                        c.raw_held = 0;
                        c.raw_up = 0;
                    }
                    c.profile = profile;
                    changed = true;
                }
                changed
            })
            .unwrap_or(false);
            if changed {
                refresh(true, false);
            }
            return 0;
        }
        RECONCILE => {
            let crossed_windows =
                l != 0 && with_context(|c| c.target != l as HWND).unwrap_or(false);
            refresh(w != 0 || crossed_windows, w != 0);
            return 0;
        }
        WM_TIMER if w == TIMER_HEALTH => {
            KillTimer(h, w);
            let mismatch = with_context(|c| {
                c.health_pending = false;
                c.health.settle(c.epoch, GetTickCount());
                (c.observed | c.input.physical() | c.input.barrier) & c.raw_up & !c.raw_held != 0
            })
            .unwrap_or(false);
            if mismatch {
                refresh(true, false);
            }
            return 0;
        }
        WM_TIMER if w == TIMER_RETRY => {
            KillTimer(h, w);
            let replace = with_context(|c| {
                c.retry_pending = false;
                c.stale
            })
            .unwrap_or(false);
            refresh(false, replace);
            return 0;
        }
        STOP => {
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(h, msg, w, l)
}

unsafe fn worker_main(
    profile: Profile,
    rx: mpsc::Receiver<Profile>,
    ready: mpsc::Sender<(isize, u32)>,
    notify: HWND,
    fixture: bool,
) -> bool {
    let name = wide("SOCDDesk.Input.4");
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: module(),
        lpszClassName: name.as_ptr(),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return false;
    }
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        name.as_ptr(),
        null(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        module(),
        null(),
    );
    if window.is_null() {
        UnregisterClassW(name.as_ptr(), module());
        return false;
    }
    let wts_ok = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) != 0;
    let focus = SetWinEventHook(
        EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_FOREGROUND,
        null_mut(),
        Some(event),
        0,
        0,
        WINEVENT_OUTOFCONTEXT,
    );
    let desktop_hook = SetWinEventHook(
        EVENT_SYSTEM_DESKTOPSWITCH,
        EVENT_SYSTEM_DESKTOPSWITCH,
        null_mut(),
        Some(event),
        0,
        0,
        WINEVENT_OUTOFCONTEXT,
    );
    let mut input = State::default();
    input.bindings = profile.bindings;
    CONTEXT.with(|c| {
        c.replace(Some(Context {
            window,
            notify,
            profile,
            rx,
            input,
            hook: null_mut(),
            hook_seen: false,
            hook_unresponsive: false,
            target: null_mut(),
            policy: Status::Starting,
            topology: Topology::Unknown,
            wts_ok,
            focus_ok: !focus.is_null(),
            desktop_ok: !desktop_hook.is_null(),
            raw_ok: false,
            session: true,
            suspended: false,
            desktop: false,
            can_send: false,
            fault: false,
            stale: false,
            observed: 0,
            raw_held: 0,
            raw_up: 0,
            sources: SourceKeys::default(),
            epoch: 0,
            health: Health::default(),
            health_pending: false,
            retry_pending: false,
            own_level: own_level(),
            fixture,
        }))
    });
    FIXTURE_THREAD.set(fixture);
    // Install from the message pump. A hook installed before a blocking
    // startup handshake can time out before the owner can service callbacks.
    PostMessageW(window, RECONCILE, 0, 0);
    if ready.send((window as isize, GetCurrentThreadId())).is_ok() {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    with_context(|c| {
        c.profile.enabled = false;
        c.input.reset(0);
    });
    refresh(false, false);
    let flushed = flush();
    let hook = with_context(|c| c.hook).unwrap_or(null_mut());
    if !hook.is_null() {
        UnhookWindowsHookEx(hook);
    }
    KillTimer(window, TIMER_HEALTH);
    KillTimer(window, TIMER_RETRY);
    if wts_ok {
        WTSUnRegisterSessionNotification(window);
    }
    if !focus.is_null() {
        UnhookWinEvent(focus);
    }
    if !desktop_hook.is_null() {
        UnhookWinEvent(desktop_hook);
    }
    CONTEXT.with(|c| c.replace(None));
    DestroyWindow(window);
    UnregisterClassW(name.as_ptr(), module());
    flushed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::monitor::classify_keyboards;
    use windows_sys::Win32::UI::Input::{RIM_TYPEHID, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE};
    #[test]
    fn selected_scope_requires_a_matching_executable_except_in_the_check_window() {
        let mut cfg = Config::default();
        let empty = Profile::new(&cfg, Surface::Home, 0);
        assert!(!empty.in_scope(false, None));
        assert!(empty.in_scope(true, None));
        cfg.apps.push(r"C:/Games/Игра.exe".into());
        let selected = Profile::new(&cfg, Surface::Home, 0);
        let game: Vec<_> = r"c:\games\игра.EXE".encode_utf16().collect();
        let other: Vec<_> = r"C:\Windows\notepad.exe".encode_utf16().collect();
        assert!(selected.in_scope(false, Some(&game)));
        assert!(!selected.in_scope(false, Some(&other)));
    }
    #[test]
    fn laptop_receiver_and_shared_keys() {
        let topology = Topology::Ambiguous(3);
        assert_eq!(
            keyboard_policy(&topology, false, false),
            (Status::Active, 3)
        );
        assert_eq!(
            keyboard_policy(&topology, true, false),
            (Status::Multiple, 3)
        );
        let mut keys = SourceKeys::default();
        for (device, bit) in [(7, 1), (7, 1), (9, 2)] {
            keys.edge(device, bit, false);
        }
        assert!(!keys.overlap);
        assert_eq!(keys.edge(9, 1, false), 3);
        assert_eq!(
            keyboard_policy(&topology, false, keys.overlap),
            (Status::SharedKey, 3)
        );
        assert_eq!(keys.edge(7, 1, true), 3);
        assert_eq!(keys.edge(9, 1, true), 2);
        assert!(keys.overlap);
        assert_eq!(keys.edge(9, 2, true), 0);
        assert!(!keys.overlap);
    }

    #[test]
    fn old_raw_backlog_cannot_confirm_removed_hook() {
        let mut health = Health::default();
        assert_eq!(health.raw(3, 10), (false, false));
        assert_eq!(health.raw(3, 20), (true, false));
        health.settle(3, 100);
        assert_eq!(health.raw(3, 32), (false, false));
        assert_eq!(health.raw(3, 130), (false, true));
        assert_eq!(health.raw(4, 150), (false, false));
    }
    #[test]
    fn second_keyboard_is_not_a_composite_mouse_interface() {
        assert_eq!(
            classify_keyboards([
                (RIM_TYPEHID, 4),
                (RIM_TYPEMOUSE, 9),
                (RIM_TYPEKEYBOARD, 7),
                (RIM_TYPEKEYBOARD, 7)
            ]),
            Topology::Single(7)
        );
        assert_eq!(
            classify_keyboards([(RIM_TYPEKEYBOARD, 1), (RIM_TYPEKEYBOARD, 7)]),
            Topology::Ambiguous(2)
        );
        assert_eq!(classify_keyboards([(RIM_TYPEHID, 4)]), Topology::Empty);
    }
}

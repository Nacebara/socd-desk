use super::{
    frequency,
    input::{
        self, Status, Worker, FIXTURE, FIXTURE_DURATION, FIXTURE_LAST_FLAGS, FIXTURE_LAST_MARKER,
        FIXTURE_SAMPLE, FIXTURE_SEEN, OWN,
    },
    module, qpc, wide,
};
use crate::{config::Config, engine::Mode, runtime::Edge};
use std::{
    cell::RefCell,
    fs::File,
    io::Write,
    path::Path,
    ptr::null_mut,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{GetSysColorBrush, COLOR_WINDOW},
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Stimulus,
    Socd,
    Other,
}

#[derive(Clone, Copy)]
struct Event {
    edge: Edge,
    origin: Origin,
    time: i64,
}

thread_local! {
    static RECEIVED: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn window(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
        let marker = GetMessageExtraInfo() as usize;
        let origin = match marker {
            FIXTURE => Origin::Stimulus,
            OWN => Origin::Socd,
            _ => Origin::Other,
        };
        RECEIVED.with_borrow_mut(|events| {
            events.push(Event {
                edge: Edge::new(
                    ((l >> 16) & 255) as u8,
                    matches!(message, WM_KEYUP | WM_SYSKEYUP),
                ),
                origin,
                time: qpc(),
            })
        });
        return 0;
    }
    DefWindowProcW(h, message, w, l)
}

unsafe fn pump(hwnd: HWND) -> bool {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
        if msg.message == WM_QUIT {
            return false;
        }
        DispatchMessageW(&msg);
    }
    GetForegroundWindow() == hwnd
}

unsafe fn wait(hwnd: HWND, duration: Duration, condition: impl Fn() -> bool) -> bool {
    let end = Instant::now() + duration;
    loop {
        if !pump(hwnd) {
            return false;
        }
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

struct Row {
    case: &'static str,
    trial: usize,
    step: usize,
    input: Edge,
    callback: Option<i64>,
    delivered: Option<i64>,
    received: usize,
    ok: bool,
    hook_events: u64,
    hook_last: Option<(u32, u64)>,
    actual: String,
}

impl Row {
    fn output(&self, out: &mut File) -> std::io::Result<()> {
        let micros = |ticks: Option<i64>| {
            ticks.map_or(String::new(), |v| {
                format!("{:.3}", v as f64 * 1.0e6 / frequency() as f64)
            })
        };
        writeln!(
            out,
            "{},{},{},{:02X},{},{},{},{},{},{},{},{},{}",
            self.case,
            self.trial,
            self.step,
            self.input.scan,
            if self.input.up { "up" } else { "down" },
            micros(self.callback),
            micros(self.delivered),
            self.received,
            self.ok,
            self.hook_events,
            self.hook_last
                .map_or(String::new(), |(flags, _)| format!("{flags:02X}")),
            self.hook_last
                .map_or(String::new(), |(_, marker)| format!("{marker:X}")),
            self.actual
        )
    }
}

fn trace(events: &[Event]) -> String {
    events
        .iter()
        .map(|event| {
            let kind = match event.origin {
                Origin::Stimulus => "stimulus",
                Origin::Socd => "socd",
                Origin::Other => "other",
            };
            let direction = if event.edge.up { "up" } else { "down" };
            format!("{kind}:{:02X}-{direction}", event.edge.scan)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct Step {
    edge: Edge,
    expected: Vec<(Edge, Origin)>,
}

fn pass(scan: u8, up: bool) -> Step {
    let edge = Edge::new(scan, up);
    Step {
        edge,
        expected: vec![(edge, Origin::Stimulus)],
    }
}

fn sequence(a: u8, b: u8, mode: Mode) -> [Step; 4] {
    let mut steps = [pass(a, false), pass(b, false), pass(b, true), pass(a, true)];
    steps[1].expected = vec![(Edge::new(a, true), Origin::Socd)];
    steps[2].expected = vec![(Edge::new(a, false), Origin::Socd)];
    if mode == Mode::Last {
        steps[1].expected.push((Edge::new(b, false), Origin::Socd));
        steps[2]
            .expected
            .insert(0, (Edge::new(b, true), Origin::Socd));
    }
    steps
}

unsafe fn exercise(
    hwnd: HWND,
    out: &mut File,
    case: &'static str,
    trial: usize,
    steps: &[Step],
    callback: bool,
) -> std::io::Result<Option<bool>> {
    let mut ok = true;
    let mut touched = [false; 256];
    for (i, step) in steps.iter().enumerate() {
        if !pump(hwnd) {
            for (scan, down) in touched.iter().enumerate() {
                if *down {
                    input::stimulus(Edge::new(scan as u8, true), FIXTURE);
                }
            }
            return Ok(None);
        }
        let count = FIXTURE_SAMPLE.load(Ordering::Acquire);
        let seen = FIXTURE_SEEN.load(Ordering::Acquire);
        let started = qpc();
        touched[step.edge.scan as usize] = !step.edge.up;
        let sent = input::stimulus(step.edge, FIXTURE);
        if sent {
            wait(hwnd, Duration::from_millis(80), || {
                RECEIVED.with_borrow(|r| r.len() >= step.expected.len())
            });
        }
        let still_focused = pump(hwnd);
        let (received, duration, correct, actual) = RECEIVED.with_borrow_mut(|r| {
            let duration = r.last().map(|event| event.time - started);
            let actual = r
                .iter()
                .map(|event| (event.edge, event.origin))
                .eq(step.expected.iter().copied());
            let detail = trace(r);
            let n = r.len();
            r.clear();
            (n, duration, actual, detail)
        });
        let sampled = FIXTURE_SAMPLE.load(Ordering::Acquire).wrapping_sub(count);
        let hook_events = FIXTURE_SEEN.load(Ordering::Acquire).wrapping_sub(seen);
        let hook_last = (hook_events != 0).then(|| {
            (
                FIXTURE_LAST_FLAGS.load(Ordering::Relaxed),
                FIXTURE_LAST_MARKER.load(Ordering::Relaxed),
            )
        });
        let step_ok = sent && correct && sampled == u64::from(callback);
        Row {
            case,
            trial,
            step: i,
            input: step.edge,
            callback: (sampled == 1).then(|| FIXTURE_DURATION.load(Ordering::Relaxed)),
            delivered: duration,
            received,
            ok: step_ok,
            hook_events,
            hook_last,
            actual,
        }
        .output(out)?;
        ok &= step_ok;
        if !still_focused {
            for (scan, down) in touched.iter().enumerate() {
                if *down {
                    input::stimulus(Edge::new(scan as u8, true), FIXTURE);
                }
            }
            return Ok(None);
        }
    }
    Ok(Some(ok))
}

pub fn run(path: &Path, benchmark: bool) -> i32 {
    unsafe { run_inner(path, benchmark).unwrap_or(2) }
}

// The fixture owns its window, message loop and input worker until returning.
unsafe fn run_inner(path: &Path, benchmark: bool) -> std::io::Result<i32> {
    let Some((_lock, false)) = super::ui::instance() else {
        return Ok(3);
    };
    let mut out = File::create(path)?;
    writeln!(
        out,
        "case,trial,step,scan,edge,callback_us,delivery_us,received,ok,hook_events,hook_flags,hook_marker,actual"
    )?;
    let name = wide("SOCDDesk.SelfTest");
    let class = WNDCLASSW {
        lpfnWndProc: Some(window),
        hInstance: module(),
        lpszClassName: name.as_ptr(),
        hbrBackground: GetSysColorBrush(COLOR_WINDOW),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Ok(2);
    }
    let h = CreateWindowExW(
        WS_EX_TOPMOST,
        name.as_ptr(),
        wide("SOCD Desk · Windows input test").as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        100,
        100,
        520,
        180,
        null_mut(),
        null_mut(),
        module(),
        null_mut(),
    );
    if h.is_null() {
        return Ok(3);
    }
    SetForegroundWindow(h);
    let status = cases(h, &mut out, benchmark);
    DestroyWindow(h);
    UnregisterClassW(name.as_ptr(), module());
    status
}

unsafe fn cases(h: HWND, out: &mut File, benchmark: bool) -> std::io::Result<i32> {
    let mut cfg = Config::default();
    if !wait(h, Duration::from_millis(250), || GetForegroundWindow() == h)
        || input::current_down(cfg.bindings, h) != 0
    {
        return Ok(3);
    }
    let [a, d, w, s] = cfg.bindings.scans;
    let trials = if benchmark { 2064 } else { 1032 };
    let mut ok = true;
    macro_rules! check {
        ($name:expr,$trial:expr,$steps:expr,$hook:expr) => {
            match exercise(h, out, $name, $trial, $steps, $hook)? {
                Some(passed) => {
                    ok &= passed;
                }
                None => return Ok(3),
            }
        };
    }
    let baseline = [pass(a, false), pass(a, true)];
    for n in 0..trials {
        check!("no_hook", n, &baseline, false);
    }
    let Some(mut worker) = Worker::start(&cfg, h, true) else {
        return Ok(1);
    };
    if !wait(h, Duration::from_millis(1400), || {
        Status::current() == Status::Active
    }) {
        return Ok(if GetForegroundWindow() == h { 1 } else { 3 });
    }
    check!("single", 0, &baseline, true);
    if FIXTURE_SAMPLE.load(Ordering::Acquire) == 0 {
        out.flush()?;
        return Ok(1);
    }
    for n in 1..trials {
        check!("single", n, &baseline, true);
    }
    for n in 0..trials {
        check!("conflict", n, &sequence(a, d, Mode::Last), true);
    }
    for (case, x, y) in [
        ("reverse", d, a),
        ("vertical", w, s),
        ("vertical_reverse", s, w),
    ] {
        for n in 0..trials { check!(case,n,&sequence(x,y,Mode::Last),true); }
    }
    let mut horizontal = sequence(a, d, Mode::Last).into_iter();
    let mut vertical = sequence(w, s, Mode::Last).into_iter();
    let dual: Vec<_> = (0..4)
        .flat_map(|_| [horizontal.next().unwrap(), vertical.next().unwrap()])
        .collect();
    for n in 0..trials {check!("both_pairs",n,&dual,true); }
    for n in 0..trials {
        check!("rapid", n, &sequence(a, d, Mode::Last), true);
    }

    let partial = sequence(a, d, Mode::Last);
    check!("held_before_off", 0, &partial[..2], true);
    let started = qpc();
    cfg.enabled = false;
    worker.apply(&cfg, super::input::Surface::Home);
    let off = wait(h, Duration::from_millis(500), || {
        Status::current() == Status::Off && RECEIVED.with_borrow(|r| !r.is_empty())
    });
    let (release_ok, count, actual, delivered) = RECEIVED.with_borrow_mut(|r| {
        let count = r.len();
        let correct = off
            && r.iter()
                .map(|e| (e.edge, e.origin))
                .eq([(Edge::new(d, true), Origin::Socd)]);
        let actual = trace(r);
        let delivered = r.last().map(|event| event.time - started);
        r.clear();
        (correct, count, actual, delivered)
    });
    ok &= release_ok;
    Row {
        case: "disable_release",
        trial: 0,
        step: 0,
        input: Edge::new(d, true),
        callback: None,
        delivered,
        received: count,
        ok: release_ok,
        hook_events: 0,
        hook_last: None,
        actual,
    }
    .output(out)?;
    check!("off_releases", 0, &[pass(d, true), pass(a, true)], false);
    check!(
        "off",
        0,
        &[pass(a, false), pass(d, false), pass(d, true), pass(a, true)],
        false
    );

    cfg.enabled = true;
    cfg.bindings.modes[0] = Mode::Neutral;
    worker.apply(&cfg, super::input::Surface::Home);
    if !wait(h, Duration::from_millis(1000), || {
        Status::current() == Status::Active
    }) {
        return Ok(1);
    }
    for n in 0..trials {check!("neutral",n,&sequence(a,d,Mode::Neutral),true); }
    ok &= worker.stop();
    out.flush()?;
    Ok(if ok { 0 } else { 1 })
}

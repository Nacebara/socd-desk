//! Observes Raw Input in a companion process of the same executable.
use super::{inspect, module, wide, Handle};
use std::{
    io::Read,
    mem::size_of,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    process::{Child, Command, Stdio},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicIsize, Ordering::Relaxed},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::{CompareStringOrdinal, CSTR_EQUAL},
    Storage::FileSystem::WriteFile,
    System::{
        Console::{GetStdHandle, STD_OUTPUT_HANDLE},
        Pipes::GetNamedPipeServerProcessId,
        Threading::{
            GetCurrentProcessId, OpenProcess, CREATE_NO_WINDOW, INFINITE, PROCESS_SYNCHRONIZE,
        },
    },
    UI::{Input::*, WindowsAndMessaging::*},
};

pub const RAW_DEVICE: u32 = WM_APP + 15;
pub const RAW_KEY: u32 = WM_APP + 16;
const MONITOR_WINDOW: u32 = 1;
const DEVICE_STATUS: u32 = 2;
const KEY_EVENT: u32 = 3;

pub struct Monitor {
    child: Child,
    window: Arc<AtomicIsize>,
    forwarder: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(worker: HWND) -> Option<Self> {
        let pid = unsafe { GetCurrentProcessId() };
        let mut child = Command::new(std::env::current_exe().ok()?)
            .args(["--input-monitor", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut pipe = child.stdout.take().expect("piped monitor stdout");
        let window = Arc::new(AtomicIsize::new(0));
        let peer = Arc::clone(&window);
        let target = worker as isize;
        let forwarder = thread::Builder::new()
            .name("socd-raw-bridge".into())
            .spawn(move || {
                let mut preview = super::preview::Preview::default();
                let mut frame = [0; 24];
                while pipe.read_exact(&mut frame).is_ok() {
                    let kind = u32::from_le_bytes(frame[0..4].try_into().unwrap());
                    let key = u64::from_le_bytes(frame[8..16].try_into().unwrap());
                    let value = u64::from_le_bytes(frame[16..24].try_into().unwrap());
                    let msg = match kind {
                        MONITOR_WINDOW => {
                            peer.store(value as isize, Relaxed);
                            continue;
                        }
                        DEVICE_STATUS => RAW_DEVICE,
                        KEY_EVENT => RAW_KEY,
                        _ => break,
                    };
                    if unsafe { PostMessageW(target as HWND, msg, key as usize, value as isize) }
                        == 0
                    {
                        break;
                    }
                    preview.event(value as usize, key, kind == DEVICE_STATUS);
                }
                peer.store(0, Relaxed);
                unsafe {
                    PostMessageW(target as HWND, RAW_DEVICE, 0, 0);
                }
            });
        match forwarder {
            Ok(forwarder) => Some(Self {
                child,
                window,
                forwarder: Some(forwarder),
            }),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                None
            }
        }
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
            && self.forwarder.as_ref().is_some_and(|t| !t.is_finished())
    }

    fn stop(&mut self) {
        let hwnd = self.window.load(Relaxed) as HWND;
        if !hwnd.is_null() && unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) } != 0 {
            let deadline = Instant::now() + Duration::from_millis(150);
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        if let Some(thread) = self.forwarder.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub enum Topology {
    #[default]
    Unknown,
    Empty,
    Single(usize),
    Ambiguous(u32),
}

pub fn classify_keyboards(entries: impl IntoIterator<Item = (u32, usize)>) -> Topology {
    let mut handles = Vec::new();
    for (kind, handle) in entries {
        if kind != RIM_TYPEKEYBOARD {
            continue;
        }
        if handle == 0 {
            return Topology::Unknown;
        }
        handles.push(handle);
    }
    handles.sort_unstable();
    handles.dedup();
    match handles.as_slice() {
        [] => Topology::Empty,
        [handle] => Topology::Single(*handle),
        _ => Topology::Ambiguous(handles.len() as u32),
    }
}

unsafe fn topology() -> Topology {
    for _ in 0..3 {
        let mut size = 0;
        let stride = size_of::<RAWINPUTDEVICELIST>() as u32;
        if GetRawInputDeviceList(null_mut(), &mut size, stride) != 0 || size > 4096 {
            return Topology::Unknown;
        }
        if size == 0 {
            return Topology::Empty;
        }
        let mut list = vec![RAWINPUTDEVICELIST::default(); size as usize];
        let count = GetRawInputDeviceList(list.as_mut_ptr(), &mut size, stride);
        if count != u32::MAX && count as usize <= list.len() {
            return classify_keyboards(
                list[..count as usize]
                    .iter()
                    .map(|d| (d.dwType, d.hDevice as usize)),
            );
        }
    }
    Topology::Unknown
}

// Pipe writes are confined to the observer process. It never installs a hook
// or injects input. Frames carry the original message time for backlog checks.
unsafe fn send(pipe: HANDLE, kind: u32, key: u64, value: u64) -> bool {
    let mut frame = [0; 24];
    frame[0..4].copy_from_slice(&kind.to_le_bytes());
    frame[8..16].copy_from_slice(&key.to_le_bytes());
    frame[16..24].copy_from_slice(&value.to_le_bytes());
    let mut written = 0;
    WriteFile(
        pipe,
        frame.as_ptr(),
        frame.len() as u32,
        &mut written,
        null_mut(),
    ) != 0
        && written == frame.len() as u32
}

unsafe fn send_topology(pipe: HANDLE) -> bool {
    let (key, value) = match topology() {
        Topology::Unknown => (0, 0),
        Topology::Empty => (1, 0),
        Topology::Single(h) => (2, h as u64),
        Topology::Ambiguous(n) => (3, u64::from(n)),
    };
    send(pipe, DEVICE_STATUS, key, value)
}

unsafe extern "system" fn observe(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let pipe = GetWindowLongPtrW(h, GWLP_USERDATA) as HANDLE;
    match message {
        WM_INPUT if !pipe.is_null() => {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            let bytes = GetRawInputData(
                l as HRAWINPUT,
                RID_INPUT,
                (&mut raw as *mut RAWINPUT).cast(),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if bytes != u32::MAX
                && raw.header.dwType == RIM_TYPEKEYBOARD
                && !raw.header.hDevice.is_null()
            {
                let key = raw.data.keyboard;
                let event = (u64::from(GetMessageTime() as u32) << 32)
                    | (u64::from(key.Flags) << 16)
                    | u64::from(key.MakeCode);
                if !send(pipe, KEY_EVENT, event, raw.header.hDevice as u64) {
                    PostQuitMessage(1);
                }
            }
        }
        WM_INPUT_DEVICE_CHANGE if !pipe.is_null() => {
            if !send_topology(pipe) {
                PostQuitMessage(1);
            }
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(h, message, w, l)
}

pub fn run(pid: u32) -> i32 {
    unsafe { observe_inner(pid) }
}

unsafe fn observe_inner(pid: u32) -> i32 {
    // Refuse to observe input without a pipe created by another instance of this executable.
    let pipe = GetStdHandle(STD_OUTPUT_HANDLE);
    let mut peer = 0;
    if pipe.is_null()
        || pipe == INVALID_HANDLE_VALUE
        || GetNamedPipeServerProcessId(pipe, &mut peer) == 0
        || pid != peer
    {
        return 2;
    }
    let Some(path) = inspect(pid, true).1 else {
        return 2;
    };
    let Ok(exe) = std::env::current_exe() else {
        return 2;
    };
    let own: Vec<_> = exe.as_os_str().encode_wide().collect();
    if CompareStringOrdinal(
        own.as_ptr(),
        own.len() as i32,
        path.as_ptr(),
        path.len() as i32,
        1,
    ) != CSTR_EQUAL
    {
        return 2;
    }
    let parent = Handle(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid));
    if parent.0.is_null() {
        return 2;
    }
    let name = wide("SOCDDesk.Observer.4");
    let class = WNDCLASSW {
        lpfnWndProc: Some(observe),
        hInstance: module(),
        lpszClassName: name.as_ptr(),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return 2;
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
        return 2;
    }
    SetWindowLongPtrW(window, GWLP_USERDATA, pipe as isize);
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
        hwndTarget: window,
    };
    let registered = RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0;
    let announced =
        registered && send(pipe, MONITOR_WINDOW, 0, window as u64) && send_topology(pipe);
    let result = if announced {
        'monitor: loop {
            let wait = MsgWaitForMultipleObjectsEx(
                1,
                &parent.0,
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            if wait == WAIT_OBJECT_0 {
                break 0;
            }
            if wait != WAIT_OBJECT_0 + 1 {
                break 1;
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    break 'monitor msg.wParam as i32;
                }
                DispatchMessageW(&msg);
            }
        }
    } else {
        2
    };
    if registered {
        let remove = RAWINPUTDEVICE {
            dwFlags: RIDEV_REMOVE,
            hwndTarget: null_mut(),
            ..device
        };
        RegisterRawInputDevices(&remove, 1, size_of::<RAWINPUTDEVICE>() as u32);
    }
    DestroyWindow(window);
    UnregisterClassW(name.as_ptr(), module());
    result
}

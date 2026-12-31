//! Windows input for the selected game controls. No keyboard hooks. Poll only
//! the configured bindings while the target window is in the foreground.
use crate::tracking::Groups;
use std::mem::size_of;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::{KeyboardAndMouse::*, *},
        WindowsAndMessaging::*,
    },
};
mod listener;
pub(super) use listener::{probe, Listener};

fn game_window() -> Option<HWND> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut buf = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut buf) as usize;
        if !buf[..n].iter().copied().eq("UnityWndClass".encode_utf16()) {
            return None;
        }
        let n = GetWindowTextW(hwnd, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
            .to_ascii_lowercase()
            .contains("tarkov")
            .then_some(hwnd)
    }
}

fn cursor() -> Option<CURSORINFO> {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetCursorInfo(&mut info).ok()?;
    }
    Some(info)
}

#[derive(Debug)]
struct Pointer {
    visible: bool,
    dx: i32,
    dy: i32,
    tolerance: i32,
}

impl Pointer {
    fn turning(&self) -> bool {
        !self.visible && self.dx.abs() <= self.tolerance && self.dy.abs() <= self.tolerance
    }
}

fn pointer(hwnd: HWND) -> Option<Pointer> {
    let info = cursor()?;
    let mut rc = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rc).ok()?;
        let mut center = POINT {
            x: rc.right / 2,
            y: rc.bottom / 2,
        };
        if !ClientToScreen(hwnd, &mut center).as_bool() {
            return None;
        }
        Some(Pointer {
            visible: info.flags.0 & CURSOR_SHOWING.0 != 0,
            dx: info.ptScreenPos.x - center.x,
            dy: info.ptScreenPos.y - center.y,
            tolerance: (rc.right.min(rc.bottom) / 30).max(16),
        })
    }
}

#[derive(Default)]
struct Motion {
    counts: i64,
    raw: i64,
    middle: bool,
}

impl Motion {
    pub fn register(hwnd: HWND, enabled: bool) -> bool {
        let mouse = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if enabled {
                RIDEV_INPUTSINK
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if enabled { hwnd } else { HWND::default() },
        };
        unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32).is_ok() }
    }

    /// The packet handle is only valid while processing this WM_INPUT message.
    pub unsafe fn input(&mut self, lp: LPARAM) {
        let mut data = RAWINPUT::default();
        let mut bytes = size_of::<RAWINPUT>() as u32;
        let got = GetRawInputData(
            HRAWINPUT(lp.0 as _),
            RID_INPUT,
            Some(std::ptr::addr_of_mut!(data).cast()),
            &mut bytes,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if got == u32::MAX || got == 0 || data.header.dwType != RIM_TYPEMOUSE.0 {
            return;
        }
        let mouse = data.data.mouse;
        self.add(
            mouse.lLastX,
            mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0,
            mouse.Anonymous.Anonymous.usButtonFlags as u32,
        );
    }

    fn add(&mut self, dx: i32, absolute: bool, flags: u32) {
        if flags & RI_MOUSE_MIDDLE_BUTTON_DOWN != 0 {
            self.middle = true;
        }
        if flags & RI_MOUSE_MIDDLE_BUTTON_UP != 0 {
            self.middle = false;
        }
        if !absolute {
            self.raw += dx as i64;
            if !self.middle {
                self.counts += dx as i64;
            }
        }
    }

    pub fn sample(&mut self, groups: &Groups) -> Sample {
        let dx = std::mem::take(&mut self.counts);
        let raw = std::mem::take(&mut self.raw);
        let Some(hwnd) = game_window() else {
            return Sample::default();
        };
        let pointer = pointer(hwnd);
        let active = pointer.as_ref().is_some_and(Pointer::turning);
        let mut mask = 0;
        for (i, group) in groups.iter().enumerate() {
            if group.iter().any(|&vk| {
                let state = unsafe { GetAsyncKeyState(vk as i32) };
                state < 0 || (i >= 9 && state & 1 != 0)
            }) {
                mask |= 1 << i;
            }
        }
        Sample {
            game: true,
            pointer,
            raw,
            free_look: self.middle,
            active,
            dx: if active { dx } else { 0 },
            mask: if active { mask } else { 0 },
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Sample {
    game: bool,
    pointer: Option<Pointer>,
    raw: i64,
    free_look: bool,
    pub active: bool,
    pub dx: i64,
    pub mask: u32,
}

fn key(vk: u16, up: bool) -> bool {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if matches!(vk,33..=40|44..=46|111|144|163|165) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    unsafe {
        let key = KEYBDINPUT {
            wVk: VIRTUAL_KEY(vk),
            wScan: MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16,
            dwFlags: flags,
            ..Default::default()
        };
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: key },
        };
        SendInput(&[input], size_of::<INPUT>() as i32) == 1
    }
}

/// Whether the fire button is down or was since the last call.
pub(super) fn fire_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) != 0 }
}

/// A press is permitted only by the explicit autoShot setting, on request
/// from the active raid. Dropping the guard always releases the same key.
pub(super) struct ScreenshotPress(u16);

impl ScreenshotPress {
    pub fn begin(vk: u16) -> Result<Self, &'static str> {
        if !(1..=255).contains(&vk) {
            return Err("key");
        }
        let front = game_window().ok_or("front")?;
        cursor()
            .filter(|info| info.flags.0 & CURSOR_SHOWING.0 == 0)
            .ok_or("pointer")?;
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0 {
            return Err("firing");
        }
        if unsafe { GetForegroundWindow() } != front {
            return Err("front");
        }
        if key(vk, false) {
            Ok(Self(vk))
        } else {
            Err("key")
        }
    }
}
impl Drop for ScreenshotPress {
    fn drop(&mut self) {
        key(self.0, true);
    }
}

/// Keep the release deadline independent of render stalls and modal dialogs.
/// If the thread cannot start, the closure drops the guard immediately.
pub(super) fn release_after_frame<T: Send + 'static>(
    key: T,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let start = std::time::Instant::now();
    std::thread::Builder::new()
        .name("screenshot release".into())
        .spawn(move || {
            std::thread::sleep(
                std::time::Duration::from_millis(35).saturating_sub(start.elapsed()),
            );
            drop(key);
        })
}

#[test]
fn free_look_and_absolute_input_do_not_turn_the_marker() {
    let mut motion = Motion::default();
    motion.add(-40, false, 0);
    motion.add(140, false, RI_MOUSE_MIDDLE_BUTTON_DOWN);
    motion.add(50, false, 0);
    motion.add(10, false, RI_MOUSE_MIDDLE_BUTTON_UP);
    motion.add(800, true, 0);
    assert_eq!(
        (motion.counts, motion.raw, motion.middle),
        (-30, 160, false)
    );
    let mut p = Pointer {
        visible: false,
        dx: 20,
        dy: -20,
        tolerance: 20,
    };
    assert!(p.turning());
    p.visible = true;
    assert!(!p.turning());
    p.visible = false;
    p.dx = 21;
    assert!(!p.turning());
}

#[test]
fn a_stalled_ui_does_not_hold_the_key() {
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct MockKey(mpsc::Sender<Instant>);
    impl Drop for MockKey {
        fn drop(&mut self) {
            let _ = self.0.send(Instant::now());
        }
    }
    let (send, recv) = mpsc::channel();
    let start = Instant::now();
    let release = release_after_frame(MockKey(send)).unwrap();
    // No dispatch or tick while the sender is waiting for key-up.
    let released = recv.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(released.duration_since(start) >= Duration::from_millis(25));
    release.join().unwrap();
}

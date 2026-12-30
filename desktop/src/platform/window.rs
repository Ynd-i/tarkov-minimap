//! OS messages are queued for the owner. Never keep a mutable reference to
//! application state across Win32 calls that can dispatch nested messages.
use super::{
    input::{Motion, Sample},
    keys,
    system::wide,
};
use crate::layout::{Point, Rect};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::mem::size_of;
use windows::{
    core::{w, Result, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const CLASS: PCWSTR = w!("TarkovMinimap.Native");
const TITLE: PCWSTR = w!("Tarkov Minimap");
const TRAY: u32 = WM_APP + 10;
const SHOW: u32 = WM_APP + 11;
const WORK: u32 = WM_APP + 12;

#[derive(Debug)]
pub(super) enum Event {
    Paint,
    Resize,
    Move,
    Down(Point),
    Up(Point),
    Right(Point),
    Double(Point),
    Hover(Option<Point>),
    Wheel(Point, f64),
    Key(u16, bool, bool, bool),
    Char(u16),
    Hotkey(usize),
    Tray(bool),
    AddTray,
    Show,
    Quit,
}

#[derive(Default)]
struct Messages {
    events: VecDeque<Event>,
    motion: Motion,
    locked: bool,
    grip: Rect,
    scale: f64,
    taskbar: u32,
    tracking: bool,
    pointer: bool,
}

thread_local! {static MESSAGES:RefCell<Messages>=RefCell::new(Messages::default());}

fn post(event: Event) {
    MESSAGES.with_borrow_mut(|m| {
        if matches!(event, Event::Hover(_)) && matches!(m.events.back(), Some(Event::Hover(_))) {
            m.events.pop_back();
        }
        m.events.push_back(event);
    });
}

fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

unsafe fn local(hwnd: HWND, lp: LPARAM, screen: bool) -> Point {
    let mut p = point(lp);
    if screen {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    let scale = MESSAGES.with_borrow(|m| m.scale.max(0.5));
    Point::new(p.x as f64 / scale, p.y as f64 / scale)
}

unsafe fn hit(hwnd: HWND, lp: LPARAM) -> u32 {
    let (grip, scale) = MESSAGES.with_borrow(|m| (m.grip, m.scale.max(0.5)));
    let p = local(hwnd, lp, true);
    let mut r = RECT::default();
    if GetClientRect(hwnd, &mut r).is_err() {
        return HTCLIENT;
    }
    let (w, h) = (r.right as f64 / scale, r.bottom as f64 / scale);
    let x = if p.x < 4. {
        -1
    } else if p.x >= w - 4. {
        1
    } else {
        0
    };
    let y = if p.y < 4. {
        -1
    } else if p.y >= h - 4. {
        1
    } else {
        0
    };
    match (x, y) {
        (-1, -1) => HTTOPLEFT,
        (1, -1) => HTTOPRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (1, 1) => HTBOTTOMRIGHT,
        (-1, _) => HTLEFT,
        (1, _) => HTRIGHT,
        (_, -1) => HTTOP,
        (_, 1) => HTBOTTOM,
        _ if grip.contains(p) => HTCAPTION,
        _ => HTCLIENT,
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST if MESSAGES.with_borrow(|m| m.locked) => {
            return LRESULT(HTTRANSPARENT as isize)
        }
        WM_NCHITTEST => return LRESULT(hit(hwnd, lp) as isize),
        WM_MOUSEACTIVATE if MESSAGES.with_borrow(|m| m.locked) => {
            return LRESULT(MA_NOACTIVATE as isize)
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(hwnd, None);
            post(Event::Paint);
        }
        WM_SIZE => post(Event::Resize),
        WM_MOVE | WM_EXITSIZEMOVE => post(Event::Move),
        WM_GETMINMAXINFO => {
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let min = (240. * MESSAGES.with_borrow(|m| m.scale.max(0.5))) as i32;
            m.ptMinTrackSize = POINT { x: min, y: min };
        }
        WM_DPICHANGED => {
            MESSAGES.with_borrow_mut(|m| m.scale = (wp.0 & 0xffff) as f64 / 96.);
            let r = *(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            post(Event::Resize);
        }
        WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 => {
            let hand = MESSAGES.with_borrow(|m| m.pointer);
            if let Ok(cursor) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(cursor);
                return LRESULT(1);
            }
        }
        WM_INPUT => {
            MESSAGES.with_borrow_mut(|m| m.motion.input(lp));
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            post(Event::Down(local(hwnd, lp, false)));
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            post(Event::Up(local(hwnd, lp, false)));
        }
        WM_LBUTTONDBLCLK => post(Event::Double(local(hwnd, lp, false))),
        WM_RBUTTONUP => post(Event::Right(local(hwnd, lp, false))),
        WM_MOUSEMOVE => {
            let track = MESSAGES.with_borrow_mut(|m| std::mem::replace(&mut m.tracking, true));
            if !track {
                let mut options = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                };
                let _ = TrackMouseEvent(&mut options);
            }
            post(Event::Hover(Some(local(hwnd, lp, false))));
        }
        WM_MOUSELEAVE => {
            MESSAGES.with_borrow_mut(|m| m.tracking = false);
            post(Event::Hover(None));
        }
        WM_MOUSEWHEEL => post(Event::Wheel(
            local(hwnd, lp, true),
            -((wp.0 >> 16) as i16 as f64),
        )),
        WM_CHAR => post(Event::Char(wp.0 as u16)),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if msg == WM_SYSKEYDOWN && wp.0 == VK_F4.0 as usize {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let down = |v: VIRTUAL_KEY| GetKeyState(v.0 as i32) < 0;
            post(Event::Key(
                wp.0 as u16,
                down(VK_CONTROL),
                down(VK_MENU),
                down(VK_SHIFT),
            ));
        }
        WM_HOTKEY => post(Event::Hotkey(wp.0)),
        TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => post(Event::Tray(false)),
            WM_RBUTTONUP => post(Event::Tray(true)),
            _ => {}
        },
        SHOW => post(Event::Show),
        WORK => post(Event::Paint),
        WM_CLOSE | WM_DESTROY => post(Event::Quit),
        _ if msg > 0 && msg == MESSAGES.with_borrow(|m| m.taskbar) => post(Event::AddTray),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

pub(super) fn messages(wait: u32) -> VecDeque<Event> {
    unsafe {
        if wait != 0 && MESSAGES.with_borrow(|m| m.events.is_empty()) {
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        let mut msg = MSG::default();
        for _ in 0..256 {
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                break;
            }
            if msg.message == WM_QUIT {
                post(Event::Quit);
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    MESSAGES.with_borrow_mut(|m| std::mem::take(&mut m.events))
}

pub(super) struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
impl Instance {
    pub fn first() -> Result<Option<Self>> {
        unsafe {
            let handle = CreateMutexW(None, false, w!(r"Local\TarkovMinimap.Native.Instance"))?;
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let guard = Self(handle);
            if exists {
                if let Ok(hwnd) = FindWindowW(CLASS, TITLE) {
                    let _ = PostMessageW(hwnd, SHOW, WPARAM(0), LPARAM(0));
                }
                return Ok(None);
            }
            Ok(Some(guard))
        }
    }
}

pub(super) struct Window {
    pub hwnd: HWND,
    icon: HICON,
    tray: bool,
    pub dpi: u32,
    pub width: u32,
    pub height: u32,
}

fn default_bounds(scale: f64) -> RECT {
    let mut wa = RECT::default();
    unsafe {
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(std::ptr::addr_of_mut!(wa).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_err()
        {
            wa.right = GetSystemMetrics(SM_CXSCREEN);
        }
    }
    let right = wa.right - (24. * scale) as i32;
    let top = wa.top + (24. * scale) as i32;
    RECT {
        left: right - (340. * scale) as i32,
        top,
        right,
        bottom: top + (372. * scale) as i32,
    }
}

fn bounds(saved: &Value, scale: f64, size: Option<(u32, u32)>) -> RECT {
    let mut r = default_bounds(scale);
    if let Some((w, h)) = size {
        r.left = r.right - w as i32;
        r.bottom = r.top + h as i32;
        return r;
    }
    let pixels = |name: &str| (saved[name].as_f64().unwrap_or_default() * scale).round() as i32;
    let (w, h) = (pixels("width"), pixels("height"));
    if !(200..=32768).contains(&w) || !(200..=32768).contains(&h) {
        return r;
    }
    let (x, y) = (pixels("x"), pixels("y"));
    let inset = (40. * scale) as i32;
    let visible = RECT {
        left: x.saturating_add(inset),
        right: x.saturating_add(w - inset),
        top: y,
        bottom: y.saturating_add(20),
    };
    if unsafe { MonitorFromRect(&visible, MONITOR_DEFAULTTONULL) }
        .0
        .is_null()
    {
        return r;
    }
    RECT {
        left: x,
        right: x.saturating_add(w),
        top: y,
        bottom: y.saturating_add(h),
    }
}

impl Window {
    pub fn new(saved: &Value, size: Option<(u32, u32)>) -> Result<Self> {
        unsafe {
            let h: HINSTANCE = GetModuleHandleW(None)?.into();
            let icon = CreateIconFromResourceEx(
                include_bytes!("../../../assets/icon.png"),
                true,
                0x30000,
                32,
                32,
                LR_DEFAULTCOLOR,
            )?;
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: h,
                lpszClassName: CLASS,
                hIcon: icon,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                style: CS_DBLCLKS,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(windows::core::Error::from_win32());
            }
            let dpi = GetDpiForSystem();
            let scale = dpi as f64 / 96.;
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            MESSAGES.with_borrow_mut(|m| {
                m.scale = scale;
                m.taskbar = taskbar;
            });
            let b = bounds(saved, scale, size);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                CLASS,
                TITLE,
                WS_POPUP,
                b.left,
                b.top,
                b.right - b.left,
                b.bottom - b.top,
                None,
                None,
                h,
                None,
            )?;
            let mut out = Self {
                hwnd,
                icon,
                tray: false,
                dpi,
                width: 0,
                height: 0,
            };
            out.resize();
            Ok(out)
        }
    }

    pub fn scale(&self) -> f64 {
        self.dpi as f64 / 96.
    }
    pub fn dimensions(&self) -> Point {
        Point::new(
            self.width as f64 / self.scale(),
            self.height as f64 / self.scale(),
        )
    }

    pub fn resize(&mut self) -> bool {
        let mut rect = RECT::default();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(48);
        if unsafe { GetClientRect(self.hwnd, &mut rect) }.is_err()
            || rect.right <= 0
            || rect.bottom <= 0
        {
            return false;
        }
        let size = (rect.right as u32, rect.bottom as u32, dpi);
        if (self.width, self.height, self.dpi) == size {
            return false;
        }
        (self.width, self.height, self.dpi) = size;
        MESSAGES.with_borrow_mut(|m| m.scale = self.scale());
        true
    }

    pub fn placement(&self) -> Option<Value> {
        let mut rect = RECT::default();
        unsafe {
            GetWindowRect(self.hwnd, &mut rect).ok()?;
        }
        let dip = |px: i32| (px as f64 / self.scale()).round() as i32;
        Some(
            json!({"x":dip(rect.left),"y":dip(rect.top),"width":dip(rect.right-rect.left),"height":dip(rect.bottom-rect.top)}),
        )
    }

    pub fn reset(&self) {
        let b = default_bounds(self.scale());
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                b.left,
                b.top,
                b.right - b.left,
                b.bottom - b.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn style(&self, settings: &Value) {
        let locked = settings["locked"] == true;
        let alpha =
            (settings["opacity"].as_f64().unwrap_or(1.).clamp(0.25, 1.) * 255.).round() as u8;
        MESSAGES.with_borrow_mut(|m| m.locked = locked);
        unsafe {
            let flags = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE).0 as isize;
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(
                self.hwnd,
                GWL_EXSTYLE,
                if locked {
                    style | flags
                } else {
                    style & !flags
                },
            );
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
            let top = if settings["alwaysOnTop"] == true {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            let _ = SetWindowPos(
                self.hwnd,
                top,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
            );
        }
    }

    pub fn grip(&self, area: Rect, pointer: bool) {
        MESSAGES.with_borrow_mut(|m| {
            m.grip = area;
            m.pointer = pointer;
        });
    }
    pub fn show(&self, focus: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if focus { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if focus {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
    }
    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }
    pub fn sample(&self, groups: &[Vec<u16>; 12]) -> Sample {
        MESSAGES.with_borrow_mut(|m| m.motion.sample(groups))
    }

    pub fn wake(&self) -> crate::imagery::scene::Wake {
        let h = self.hwnd.0 as usize;
        std::sync::Arc::new(move || unsafe {
            let _ = PostMessageW(HWND(h as _), WORK, WPARAM(0), LPARAM(0));
        })
    }

    fn tray_data(&self) -> NOTIFYICONDATAW {
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        let tip = wide("Tarkov Minimap");
        icon.szTip[..tip.len()].copy_from_slice(&tip);
        icon
    }
    pub fn add_tray(&mut self) -> bool {
        self.tray = unsafe { Shell_NotifyIconW(NIM_ADD, &self.tray_data()).as_bool() };
        self.tray
    }

    pub fn tray_menu(&self, settings: &Value) -> Result<i32> {
        unsafe {
            let menu = CreatePopupMenu()?;
            let checked = |key: &str| {
                if settings[key] == true {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                }
            };
            AppendMenuW(
                menu,
                MF_STRING,
                1,
                if self.visible() {
                    w!("Hide minimap")
                } else {
                    w!("Show minimap")
                },
            )?;
            AppendMenuW(
                menu,
                MF_STRING | checked("locked"),
                2,
                w!("Lock (click-through)"),
            )?;
            AppendMenuW(
                menu,
                MF_STRING | checked("alwaysOnTop"),
                3,
                w!("Always on top"),
            )?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu, MF_STRING, 4, w!("Reset window position"))?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu, MF_STRING, 5, w!("Quit"))?;
            let mut p = POINT::default();
            GetCursorPos(&mut p)?;
            let _ = SetForegroundWindow(self.hwnd);
            let answer = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(self.hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            Ok(answer.0)
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.tray {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.tray_data());
            }
            keys::unregister(self.hwnd);
            let _ = DestroyWindow(self.hwnd);
            let _ = DestroyIcon(self.icon);
        }
    }
}

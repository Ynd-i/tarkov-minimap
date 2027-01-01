//! OS messages are queued for the owner. Never keep a mutable reference to
//! application state across Win32 calls that can dispatch nested messages.
use super::{keys, system::wide};
use crate::layout::{Point, Rect};
use crate::timings;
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
    Cancel,
    SettingsChanged,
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
    locked: bool,
    grip: Rect,
    footer: Option<(Rect, Option<Rect>)>,
    scale: f64,
    taskbar: u32,
    leave_message: u32,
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
    let p = local(hwnd, lp, true);
    let mut r = RECT::default();
    if GetClientRect(hwnd, &mut r).is_err() {
        return HTCLIENT;
    }
    MESSAGES.with_borrow(|m| {
        let scale = m.scale.max(0.5);
        hit_region(m, p, r.right as f64 / scale, r.bottom as f64 / scale)
    })
}

fn hit_region(m: &Messages, p: Point, w: f64, h: f64) -> u32 {
    let draggable = m.grip.contains(p)
        || m.footer
            .is_some_and(|(area, side)| area.contains(p) && !side.is_some_and(|r| r.contains(p)));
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
        _ if draggable => HTCAPTION,
        _ => HTCLIENT,
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // WS_THICKFRAME enables the system sizing loop. Keep the entire popup
        // as client area so the frame doesn't cover or inset the map.
        WM_NCCALCSIZE => return LRESULT(0),
        WM_NCHITTEST if MESSAGES.with_borrow(|m| m.locked) => {
            return LRESULT(HTTRANSPARENT as isize)
        }
        WM_NCHITTEST => return LRESULT(hit(hwnd, lp) as isize),
        WM_MOUSEACTIVATE if MESSAGES.with_borrow(|m| m.locked) => {
            return LRESULT(MA_NOACTIVATE as isize)
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            // ValidateRect alone can leave a hidden layered window with
            // pending non-client paint. Complete the Windows paint cycle
            // even before the first show, without creating a graphics device.
            let mut paint = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut paint);
            let _ = EndPaint(hwnd, &paint);
            if IsWindowVisible(hwnd).as_bool() {
                post(Event::Paint);
            }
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
            set_bounds(hwnd, *(lp.0 as *const RECT));
            post(Event::Resize);
        }
        WM_SETTINGCHANGE => {
            post(Event::SettingsChanged);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_DISPLAYCHANGE => {
            let mut r = RECT::default();
            if !IsIconic(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() {
                let screens = monitors();
                if !screens.is_empty() && !screens.iter().any(|m| m.reachable(r)) {
                    set_bounds(hwnd, default_bounds(GetDpiForSystem() as f64 / 96.));
                }
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_SETCURSOR if lp.0 as u16 == HTCLIENT as u16 => {
            let hand = MESSAGES.with_borrow(|m| m.pointer);
            if let Ok(cursor) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(cursor);
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(hwnd);
            post(Event::Down(local(hwnd, lp, false)));
        }
        WM_LBUTTONUP => {
            // ReleaseCapture synchronously sends WM_CAPTURECHANGED. Finish
            // the normal click before the cancellation reaches the owner.
            post(Event::Up(local(hwnd, lp, false)));
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            post(Event::Cancel);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_RBUTTONUP => post(Event::Right(local(hwnd, lp, false))),
        WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
            let nonclient = msg == WM_NCMOUSEMOVE;
            let (leave, flags) = if nonclient {
                (WM_NCMOUSELEAVE, TME_LEAVE | TME_NONCLIENT)
            } else {
                (WM_MOUSELEAVE, TME_LEAVE)
            };
            if MESSAGES.with_borrow(|m| m.leave_message != leave) {
                let mut options = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: flags,
                    hwndTrack: hwnd,
                    ..Default::default()
                };
                if TrackMouseEvent(&mut options).is_ok() {
                    MESSAGES.with_borrow_mut(|m| m.leave_message = leave);
                }
            }
            let hover =
                (!nonclient || wp.0 == HTCAPTION as usize).then(|| local(hwnd, lp, nonclient));
            post(Event::Hover(hover));
            if nonclient {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
        }
        // A delayed client leave must not cancel the new caption hover, or vice versa.
        WM_MOUSELEAVE | WM_NCMOUSELEAVE if MESSAGES.with_borrow(|m| m.leave_message == msg) => {
            MESSAGES.with_borrow_mut(|m| m.leave_message = 0);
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

pub(super) fn reduced_motion() -> bool {
    let mut enabled = BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::addr_of_mut!(enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && !enabled.as_bool()
    }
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

unsafe fn set_bounds(hwnd: HWND, r: RECT) {
    let _ = SetWindowPos(
        hwnd,
        None,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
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

struct Monitor {
    device: String,
    screen: RECT,
    work: RECT,
    dpi: u32,
}

impl Monitor {
    fn read(handle: HMONITOR) -> Option<Self> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !unsafe { GetMonitorInfoW(handle, std::ptr::addr_of_mut!(info).cast()) }.as_bool() {
            return None;
        }
        let end = info.szDevice.iter().position(|&v| v == 0)?;
        let (mut dpi, mut y) = (0, 0);
        unsafe {
            if GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut y).is_err() || dpi == 0 {
                dpi = GetDpiForSystem();
            }
        }
        Some(Self {
            device: String::from_utf16_lossy(&info.szDevice[..end]),
            screen: info.monitorInfo.rcMonitor,
            work: info.monitorInfo.rcWork,
            dpi,
        })
    }

    fn scale(&self) -> f64 {
        self.dpi as f64 / 96.
    }

    // Electron stores integer desktop DIPs. Anchor each display at its edge
    // nearest the primary origin, scaling only the distance within it.
    fn dip_origin(&self, primary_scale: f64) -> Point {
        let axis = |start: i32, end: i32| {
            let anchor = 0.clamp(start, end);
            anchor as f64 / primary_scale + (start - anchor) as f64 / self.scale()
        };
        Point::new(
            axis(self.screen.left, self.screen.right),
            axis(self.screen.top, self.screen.bottom),
        )
    }

    fn placement(&self, r: RECT, primary_scale: f64) -> Value {
        let origin = self.dip_origin(primary_scale);
        let dip = |px: i32| px as f64 / self.scale();
        let x = dip(r.left - self.screen.left);
        let y = dip(r.top - self.screen.top);
        json!({
            "x": (origin.x + x).round() as i32, "y": (origin.y + y).round() as i32,
            "width": dip(r.right - r.left).round() as i32,
            "height": dip(r.bottom - r.top).round() as i32,
            "monitor": {"device": self.device, "x": x, "y": y}
        })
    }

    fn reachable(&self, r: RECT) -> bool {
        let margin = (40. * self.scale()).round() as i32;
        r.right > self.work.left + margin
            && r.left < self.work.right - margin
            && r.top > self.work.top - margin / 2
            && r.top < self.work.bottom - margin
    }

    fn candidate(&self, saved: &Value, primary_scale: f64) -> Option<RECT> {
        let offset = if let Some(m) = saved.get("monitor") {
            // Never reinterpret a disconnected monitor's offsets as a location
            // on a different display, even if its old desktop bounds overlap.
            if m["device"].as_str()? != self.device {
                return None;
            }
            Point::new(m["x"].as_f64()?, m["y"].as_f64()?)
        } else {
            let origin = self.dip_origin(primary_scale);
            Point::new(
                saved["x"].as_f64()? - origin.x,
                saved["y"].as_f64()? - origin.y,
            )
        };
        let pixels = |dip: f64| (dip * self.scale()).round() as i32;
        let dimension = |value: &Value| {
            let dip = value.as_f64()?;
            let px = pixels(dip);
            (dip >= 200. && px <= 32768).then_some(px)
        };
        let left = self.screen.left.checked_add(pixels(offset.x))?;
        let top = self.screen.top.checked_add(pixels(offset.y))?;
        Some(RECT {
            left,
            top,
            right: left.checked_add(dimension(&saved["width"])?)?,
            bottom: top.checked_add(dimension(&saved["height"])?)?,
        })
    }
}

fn restore(saved: &Value, screens: &[Monitor], primary_scale: f64) -> Option<(RECT, u32)> {
    // A window can straddle two displays. Choose its largest overlap in DIPs
    // for legacy bounds, and allow the title bar on either display.
    screens
        .iter()
        .filter_map(|m| {
            let r = m.candidate(saved, primary_scale)?;
            let s = m.screen;
            let w = r.right.min(s.right).saturating_sub(r.left.max(s.left));
            let h = r.bottom.min(s.bottom).saturating_sub(r.top.max(s.top));
            if w <= 0 || h <= 0 || !screens.iter().any(|screen| screen.reachable(r)) {
                return None;
            }
            let area = w as f64 * h as f64 / m.scale().powi(2);
            Some((area.round() as i64, r, m.dpi))
        })
        .max_by_key(|(area, _, _)| *area)
        .map(|(_, r, dpi)| (r, dpi))
}

fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        if let Some(monitor) = Monitor::read(h) {
            (*(data.0 as *mut Vec<Monitor>)).push(monitor);
        }
        BOOL(1)
    }
    let mut screens = Vec::new();
    unsafe {
        let data = LPARAM(std::ptr::addr_of_mut!(screens) as isize);
        let _ = EnumDisplayMonitors(None, None, Some(collect), data);
    }
    screens
}

fn bounds(saved: &Value, size: Option<(u32, u32)>) -> (RECT, u32) {
    let dpi = unsafe { GetDpiForSystem() };
    let scale = dpi as f64 / 96.;
    let mut r = default_bounds(scale);
    if let Some((w, h)) = size {
        r.left = r.right - w as i32;
        r.bottom = r.top + h as i32;
    } else if saved.is_object() {
        if let Some(restored) = restore(saved, &monitors(), scale) {
            return restored;
        }
    }
    (r, dpi)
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
            let (b, dpi) = bounds(saved, size);
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            MESSAGES.with_borrow_mut(|m| {
                m.scale = dpi as f64 / 96.;
                m.taskbar = taskbar;
            });
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_APPWINDOW,
                CLASS,
                TITLE,
                WS_POPUP | WS_THICKFRAME,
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
        self.grip(Rect::default(), false);
        self.footer(None, None);
        true
    }

    pub fn placement(&self) -> Option<Value> {
        let mut rect = RECT::default();
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                return None;
            }
            GetWindowRect(self.hwnd, &mut rect).ok()?;
            let monitor = Monitor::read(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONULL))?;
            Some(monitor.placement(rect, GetDpiForSystem() as f64 / 96.))
        }
    }

    pub fn reset(&self) {
        unsafe {
            set_bounds(self.hwnd, default_bounds(GetDpiForSystem() as f64 / 96.));
        }
    }

    pub fn style(&self, settings: &Value) {
        let locked = settings["locked"] == true;
        let alpha =
            (settings["opacity"].as_f64().unwrap_or(1.).clamp(0.25, 1.) * 255.).round() as u8;
        MESSAGES.with_borrow_mut(|m| m.locked = locked);
        unsafe {
            let overlay = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize;
            let app = WS_EX_APPWINDOW.0 as isize;
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let next = (style & !(overlay | app)) | if locked { overlay } else { app };
            // The shell only rebuilds the taskbar button when a window is shown.
            let reshow = style != next && self.visible();
            if reshow {
                self.hide();
            }
            if style != next {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
            }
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
            if reshow {
                self.show(false);
            }
        }
    }

    pub fn grip(&self, area: Rect, pointer: bool) {
        MESSAGES.with_borrow_mut(|m| {
            m.grip = area;
            m.pointer = pointer;
        });
    }
    pub fn footer(&self, area: Option<Rect>, exclusion: Option<Rect>) {
        MESSAGES.with_borrow_mut(|m| m.footer = area.map(|rect| (rect, exclusion)));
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
    pub fn release_pointer(&self) {
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }

    // Mail and input handlers decide whether the result changes the frame.
    pub fn wake(&self) -> crate::imagery::scene::Wake {
        self.signal(WM_NULL)
    }
    pub fn repaint(&self) -> crate::imagery::scene::Wake {
        self.signal(WORK)
    }
    fn signal(&self, message: u32) -> crate::imagery::scene::Wake {
        let h = self.hwnd.0 as usize;
        std::sync::Arc::new(move || unsafe {
            let _ = PostMessageW(HWND(h as _), message, WPARAM(0), LPARAM(0));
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
            timings::waited();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn monitor(device: &str, left: i32, dpi: u32) -> Monitor {
        Monitor {
            device: device.into(),
            screen: rect(left, 0, left + 1920, 1080),
            work: rect(left, 0, left + 1920, 1040),
            dpi,
        }
    }

    #[test]
    fn mixed_dpi_placement_round_trips_and_tracks_the_display() {
        let secondary = monitor("second", 1920, 144);
        let r = rect(2100, 151, 2610, 709);
        let saved = secondary.placement(r, 1.);
        assert_eq!(saved["x"], 2040);
        assert_eq!(saved["y"], 101);
        assert_eq!(saved["width"], 340);
        assert_eq!(saved["height"], 372);
        assert_eq!(
            restore(&saved, &[monitor("primary", 0, 96), secondary], 1.),
            Some((r, 144))
        );

        // Same monitor, now on the left at 125% with a 150% primary.
        let moved = monitor("second", -1920, 120);
        assert_eq!(
            restore(&saved, &[moved], 1.5),
            Some((rect(-1770, 126, -1345, 591), 120))
        );
    }

    #[test]
    fn legacy_desktop_dips_work_to_either_side_of_the_primary() {
        for (left, x) in [(1920, 2040), (-1920, -1160)] {
            let screens = [monitor("primary", 0, 96), monitor("second", left, 144)];
            let legacy = json!({"x": x, "y": 100, "width": 340, "height": 372});
            let r = rect(left + 180, 150, left + 690, 708);
            assert_eq!(restore(&legacy, &screens, 1.), Some((r, 144)));
            let mut saved = screens[1].placement(r, 1.);
            saved.as_object_mut().unwrap().remove("monitor");
            assert_eq!(saved, legacy);
        }
    }

    #[test]
    fn a_window_between_displays_can_have_its_title_on_the_other_monitor() {
        let legacy = json!({"x": 1840, "y": 100, "width": 340, "height": 372});
        let screens = [monitor("primary", 0, 96), monitor("second", 1920, 144)];
        assert_eq!(
            restore(&legacy, &screens, 1.),
            Some((rect(1800, 150, 2310, 708), 144))
        );

        let lower = Monitor {
            device: "lower".into(),
            screen: rect(0, 1080, 1920, 2160),
            work: rect(0, 1080, 1920, 2120),
            dpi: 144,
        };
        let r = rect(300, 970, 810, 1528);
        let saved = lower.placement(r, 1.);
        assert_eq!(
            restore(&saved, &[monitor("primary", 0, 96), lower], 1.),
            Some((r, 144))
        );
    }

    #[test]
    fn missing_display_or_inaccessible_title_uses_default_bounds() {
        let mut saved = monitor("detached", 1920, 144).placement(rect(2100, 150, 2610, 708), 1.);
        saved["x"] = 100.into();
        assert_eq!(bounds(&saved, None), bounds(&Value::Null, None));
        let screens = [monitor("second", 1920, 144)];
        for (x, y) in [(120., 680.), (1260., 10.), (120., -20.), (1.0e30, 10.)] {
            saved["monitor"] = json!({"device": "second", "x": x, "y": y});
            assert_eq!(restore(&saved, &screens, 1.), None);
        }
    }

    #[test]
    fn footer_drag_keeps_side_clickable_and_edges_resizable() {
        let mut messages = Messages {
            grip: Rect::new(50., 0., 100., 30.),
            footer: Some((
                Rect::new(0., 352., 340., 372.),
                Some(Rect::new(40., 352., 300., 372.)),
            )),
            ..Default::default()
        };
        let hit = |m: &Messages, x, y| hit_region(m, Point::new(x, y), 340., 372.);
        assert_eq!(hit(&messages, 75., 10.), HTCAPTION);
        assert_eq!(hit(&messages, 20., 362.), HTCAPTION);
        assert_eq!(hit(&messages, 100., 362.), HTCLIENT);
        assert_eq!(hit(&messages, 100., 368.), HTBOTTOM);
        assert_eq!(hit(&messages, 338., 370.), HTBOTTOMRIGHT);
        assert_eq!(hit(&messages, 338., 100.), HTRIGHT);
        messages.footer = None;
        assert_eq!(hit(&messages, 20., 362.), HTCLIENT);
    }

    #[test]
    fn popup_uses_the_whole_frame_and_tracks_caption_hover_in_client_dips() {
        let win = Window::new(&Value::Null, None).unwrap();
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(win.hwnd, &mut r).unwrap();
            assert_eq!(r.right - r.left, win.width as i32);
            assert_eq!(r.bottom - r.top, win.height as i32);

            let x = 20;
            let y = win.height as i32 - 10;
            let position =
                LPARAM((((r.top + y) as u16 as isize) << 16) | (r.left + x) as u16 as isize);
            let expected = Point::new(x as f64 / win.scale(), y as f64 / win.scale());
            // Simulate an active tracker without moving the real pointer over the hidden window.
            MESSAGES.with_borrow_mut(|m| m.leave_message = WM_NCMOUSELEAVE);
            SendMessageW(
                win.hwnd,
                WM_NCMOUSEMOVE,
                WPARAM(HTCAPTION as usize),
                position,
            );
            SendMessageW(win.hwnd, WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
            MESSAGES.with_borrow(|m| {
                assert!(matches!(m.events.back(), Some(Event::Hover(Some(p))) if *p == expected));
            });
            SendMessageW(win.hwnd, WM_NCMOUSELEAVE, WPARAM(0), LPARAM(0));
            MESSAGES.with_borrow(|m| assert!(matches!(m.events.back(), Some(Event::Hover(None)))));
            messages(0);
            win.wake()();
            assert!(!messages(100).iter().any(|e| matches!(e, Event::Paint)));
            win.repaint()();
            assert!(messages(100).iter().any(|e| matches!(e, Event::Paint)));

            SendMessageW(win.hwnd, WM_LBUTTONDBLCLK, WPARAM(0), LPARAM(0));
            assert_eq!(GetCapture(), win.hwnd);
            SendMessageW(win.hwnd, WM_LBUTTONUP, WPARAM(0), LPARAM(0));
            let mut click = messages(0);
            assert!(matches!(click.pop_front(), Some(Event::Down(_))));
            assert!(matches!(click.pop_front(), Some(Event::Up(_))));
            assert!(matches!(click.pop_front(), Some(Event::Cancel)));
            SendMessageW(win.hwnd, WM_LBUTTONDOWN, WPARAM(0), LPARAM(0));
            SendMessageW(win.hwnd, WM_CANCELMODE, WPARAM(0), LPARAM(0));
            assert_ne!(GetCapture(), win.hwnd);
            let canceled = messages(0);
            assert!(canceled.iter().any(|e| matches!(e, Event::Cancel)));
            assert!(!canceled.iter().any(|e| matches!(e, Event::Up(_))));
        }
    }
}

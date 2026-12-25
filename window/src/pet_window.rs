//! The pet's window on Windows. It is a picture that the system lays over the others:
//! clicks go through it, it never gets the keyboard and is not on the taskbar. It has a
//! thread of its own, which sleeps between pictures.

use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST,
    MSG, PostMessageW, RegisterClassW, SPI_GETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW, ULW_ALPHA,
    UpdateLayeredWindow, WM_APP, WM_CLOSE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_sys::w;

use crate::pet::{Album, Frame, Life, Look, SIZE as POINTS};

const LOOKS_NEW: u32 = WM_APP + 1;
const GO: u32 = WM_APP + 2;
/// How often a hidden pet looks whether it may come back.
const HIDDEN: Duration = Duration::from_secs(3);

pub struct Pet {
    /// The window's handle, which other threads may only send messages to.
    window: isize,
    look: Arc<Mutex<Look>>,
    thread: Option<JoinHandle<()>>,
}

impl Pet {
    /// `None` if the system refuses.
    pub fn start(look: Look) -> Option<Self> {
        let look = Arc::new(Mutex::new(look));
        let shared = look.clone();
        let (tell, told) = mpsc::channel();
        let run = move || {
            if let Some(mut window) = Window::open(shared) {
                let _ = tell.send(window.handle as isize);
                window.live();
            }
        };
        let thread = std::thread::Builder::new().name("pet".into()).spawn(run);
        let thread = Some(thread.ok()?);
        let window = told.recv().ok()?;
        Some(Self {
            window,
            look,
            thread,
        })
    }

    pub fn set(&self, new: Look) {
        let mut look = self.look.lock().unwrap_or_else(|e| e.into_inner());
        if *look != new {
            *look = new;
            self.send(LOOKS_NEW);
        }
    }

    fn send(&self, message: u32) {
        // SAFETY: only names a window. If it is gone, nothing happens.
        unsafe { PostMessageW(self.window as HWND, message, 0, 0) };
    }
}

impl Drop for Pet {
    fn drop(&mut self) {
        self.send(GO);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The usual answers, but another program cannot close the pet alone: its thread would
/// wait for messages to a window that is gone. The pet leaves with its `Pet`.
///
/// # Safety
/// Only for the system to call, with the arguments of a message.
unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    more: WPARAM,
    rest: LPARAM,
) -> LRESULT {
    if message == WM_CLOSE {
        return 0;
    }
    // SAFETY: hands on what the system gave.
    unsafe { DefWindowProcW(window, message, more, rest) }
}

struct Window {
    handle: HWND,
    look: Arc<Mutex<Look>>,
    album: Album,
    canvas: Option<Canvas>,
    life: Life,
    /// Pixels for each point.
    scale: f32,
    shown: Option<(Frame, POINT)>,
    visible: bool,
    timer: Duration,
}

impl Window {
    fn open(look: Arc<Mutex<Look>>) -> Option<Self> {
        let name = w!("TokhogPet");
        // SAFETY: plain calls whose pointers live until they return. The class stays
        // registered, so a second time only fails to register it again.
        let handle = unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(answer),
                hInstance: module,
                lpszClassName: name,
                ..std::mem::zeroed()
            };
            RegisterClassW(&class);
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                name,
                w!("Tokhog pet"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            )
        };
        if handle.is_null() {
            return None;
        }
        // SAFETY: has no arguments.
        let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let seed = now.map_or(1, |t| t.subsec_nanos());
        let first = look.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let area = work_area();
        let middle = (area.right - area.left) as f32 / scale * 0.6;
        Some(Self {
            handle,
            look,
            album: Album::new(first, scale),
            canvas: None,
            life: Life::new(middle, seed),
            scale,
            shown: None,
            visible: false,
            timer: Duration::ZERO,
        })
    }

    fn live(&mut self) {
        let mut last = Instant::now();
        self.go(0.0);
        loop {
            // SAFETY: `message` is a plain structure that the call fills.
            let message = unsafe {
                let mut message: MSG = std::mem::zeroed();
                if GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) <= 0 {
                    return;
                }
                message
            };
            match message.message {
                GO => return,
                LOOKS_NEW => {
                    let look = self.look.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    self.album = Album::new(look, self.scale);
                    self.shown = None;
                }
                WM_TIMER => {}
                _ => {
                    // SAFETY: hands on what `GetMessageW` gave.
                    unsafe { DispatchMessageW(&message) };
                    continue;
                }
            }
            let passed = last.elapsed().as_secs_f32();
            last = Instant::now();
            self.go(passed);
        }
    }

    /// Shows what comes next, and sets the timer for what follows.
    fn go(&mut self, seconds: f32) {
        let wait = if in_the_way() {
            self.set_visible(false);
            HIDDEN
        } else {
            let area = work_area();
            let room = (area.right - area.left) as f32 / self.scale - POINTS.x;
            let mood = self.mood();
            let (frame, wait) = self.life.go(mood, seconds, room);
            let [_, high] = self.album.pixels();
            let at = POINT {
                x: area.left + (self.life.x * self.scale).round() as i32,
                y: area.bottom - high as i32,
            };
            self.show(frame, at);
            self.set_visible(true);
            wait
        };
        if wait != self.timer {
            self.timer = wait;
            // SAFETY: a timer of our own window, without a function to call.
            unsafe { SetTimer(self.handle, 1, wait.as_millis() as u32, None) };
        }
        // A slow pace means that it stands or sleeps for a while.
        if wait > Duration::from_millis(100) {
            self.album.rest();
        }
    }

    fn mood(&self) -> crate::hogs::Mood {
        self.look.lock().unwrap_or_else(|e| e.into_inner()).mood
    }

    fn set_visible(&mut self, visible: bool) {
        if visible != self.visible {
            self.visible = visible;
            let how = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            // SAFETY: our own window.
            unsafe {
                ShowWindow(self.handle, how);
                // Others may have come above it.
                let keep = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
                SetWindowPos(self.handle, HWND_TOPMOST, 0, 0, 0, 0, keep);
            }
        }
    }

    fn show(&mut self, frame: Frame, at: POINT) {
        if let Some((old, before)) = &self.shown
            && *old == frame
        {
            if (before.x, before.y) != (at.x, at.y) {
                // SAFETY: our own window.
                unsafe {
                    let keep = SWP_NOACTIVATE | SWP_NOSIZE;
                    SetWindowPos(self.handle, HWND_TOPMOST, at.x, at.y, 0, 0, keep);
                }
                self.shown = Some((frame, at));
            }
            return;
        }
        let pixels = self.album.pixels();
        if self.canvas.is_none() {
            self.canvas = Canvas::new(pixels);
        }
        let Some(canvas) = &mut self.canvas else {
            return;
        };
        canvas.pixels().copy_from_slice(self.album.picture(frame));
        let size = SIZE {
            cx: pixels[0] as i32,
            cy: pixels[1] as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the window and the canvas are ours, and the rest lives until the call
        // returns.
        unsafe {
            UpdateLayeredWindow(
                self.handle,
                std::ptr::null_mut(),
                &at,
                &size,
                canvas.dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            );
        }
        self.shown = Some((frame, at));
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: made on this thread, and not used any more.
        unsafe { DestroyWindow(self.handle) };
    }
}

/// Memory that the system can show.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u32,
    len: usize,
}

impl Canvas {
    fn new([wide, high]: [usize; 2]) -> Option<Self> {
        // SAFETY: the structures are plain and live until the calls return. `bits` stays
        // valid as long as the bitmap, and that is deleted only in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wide as i32,
                // Below zero puts the first row on top.
                biHeight: -(high as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = std::ptr::null_mut();
            let none = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, none, 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                before: SelectObject(dc, bitmap),
                bits: bits.cast(),
                len: wide * high,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap has `len` pixels of four bytes, and only this thread uses it.
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.len) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: all three came from `new`.
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// The main screen without the taskbar.
fn work_area() -> RECT {
    let mut area = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: the call fills the rectangle it gets.
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    area
}

/// While a game, a film or a talk fills the screen.
fn in_the_way() -> bool {
    let mut state = 0;
    // SAFETY: the call fills the number it gets.
    let result = unsafe { SHQueryUserNotificationState(&mut state) };
    let full = [
        QUNS_BUSY,
        QUNS_RUNNING_D3D_FULL_SCREEN,
        QUNS_PRESENTATION_MODE,
    ];
    result == 0 && full.contains(&state)
}

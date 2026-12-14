//! Chained game-window input interception. No renderer, worker or cursor warp.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
type H = *mut c_void;
#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}
#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(align(8))]
struct RawBuffer([u8; 48]);
#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> H;
    fn GetWindowThreadProcessId(h: H, p: *mut u32) -> u32;
    fn GetClientRect(h: H, r: *mut Rect) -> i32;
    fn GetCursorPos(p: *mut Point) -> i32;
    fn ScreenToClient(h: H, p: *mut Point) -> i32;
    fn GetWindowLongPtrW(h: H, index: i32) -> isize;
    fn SetWindowLongPtrW(h: H, index: i32, value: isize) -> isize;
    fn CallWindowProcW(p: usize, h: H, m: u32, w: usize, l: isize) -> isize;
    fn DefWindowProcW(h: H, m: u32, w: usize, l: isize) -> isize;
    fn GetRawInputData(h: H, command: u32, data: *mut u8, size: *mut u32, header: u32) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn SetLastError(e: u32);
    fn GetLastError() -> u32;
}
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static PREVIOUS: AtomicUsize = AtomicUsize::new(0);
static UNTIL: AtomicU64 = AtomicU64::new(0);
static POINTER: AtomicBool = AtomicBool::new(false);
static CONSOLE_KEY: AtomicUsize = AtomicUsize::new(0xc0);
static RELOAD_KEY: AtomicUsize = AtomicUsize::new(0x2d);
pub fn set_reserved(console: i32, reload: i32) {
    if (0..256).contains(&console) {
        CONSOLE_KEY.store(console as usize, Ordering::Release);
    }
    if (0..256).contains(&reload) {
        RELOAD_KEY.store(reload as usize, Ordering::Release);
    }
}
fn reserved(vk: u32) -> bool {
    vk != 0
        && (vk as usize == CONSOLE_KEY.load(Ordering::Acquire)
            || vk as usize == RELOAD_KEY.load(Ordering::Acquire))
}
static DX: AtomicI32 = AtomicI32::new(0);
static DY: AtomicI32 = AtomicI32::new(0);
static CLICK: AtomicUsize = AtomicUsize::new(0);
static RAW: AtomicUsize = AtomicUsize::new(0);
static LEFT: AtomicBool = AtomicBool::new(false);
static CONFLICT: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: AtomicUsize = AtomicUsize::new(0);
static RAW_DOWN: AtomicU64 = AtomicU64::new(0);
static WINDOW_DOWN: AtomicU64 = AtomicU64::new(0);
static EDGES: AtomicU64 = AtomicU64::new(0);
pub fn interrupted() -> Option<&'static str> {
    match INTERRUPTED.swap(0, Ordering::AcqRel) {
        1 => Some("WM_KILLFOCUS"),
        2 => Some("WM_ACTIVATEAPP inactive"),
        3 => Some("console/reload window key"),
        4 => Some("console/reload raw key"),
        _ => None,
    }
}
pub fn evidence() -> String {
    format!(
        "mouse left={} pending={} raw_down={} window_down={} accepted_edges={}",
        LEFT.load(Ordering::Acquire),
        CLICK.load(Ordering::Acquire),
        RAW_DOWN.load(Ordering::Relaxed),
        WINDOW_DOWN.load(Ordering::Relaxed),
        EDGES.load(Ordering::Relaxed)
    )
}
// Drain consumes no UI actions. Keep LEFT's held-edge latch intact until release.
pub fn discard_pending() {
    DX.store(0, Ordering::Relaxed);
    DY.store(0, Ordering::Relaxed);
    CLICK.store(0, Ordering::Relaxed);
    RAW.store(0, Ordering::Relaxed);
}
fn button(down: bool) {
    if down {
        if !LEFT.swap(true, Ordering::AcqRel) {
            if crate::menu::DEBUG.load(Ordering::Relaxed) {
                EDGES.fetch_add(1, Ordering::Relaxed);
            }
            CLICK.store(1, Ordering::Release);
        }
    } else {
        LEFT.store(false, Ordering::Release);
    }
}
pub fn relay(dx: i32, dy: i32, buttons: u16) {
    DX.fetch_add(dx.clamp(-8192, 8192), Ordering::Relaxed);
    DY.fetch_add(dy.clamp(-8192, 8192), Ordering::Relaxed);
    RAW.store(1, Ordering::Release);
    if buttons & 1 != 0 {
        if crate::menu::DEBUG.load(Ordering::Relaxed) {
            RAW_DOWN.fetch_add(1, Ordering::Relaxed);
        }
        button(true)
    }
    if buttons & 2 != 0 {
        button(false)
    }
}
pub fn foreground() -> Option<usize> {
    unsafe {
        let h = GetForegroundWindow();
        let mut pid = 0;
        if !h.is_null()
            && GetWindowThreadProcessId(h, &mut pid) != 0
            && pid == GetCurrentProcessId()
        {
            Some(h as usize)
        } else {
            None
        }
    }
}
pub fn owner() -> Option<usize> {
    let h = WINDOW.load(Ordering::Acquire);
    (h != 0).then_some(h)
}
fn active(h: H) -> bool {
    UNTIL.load(Ordering::Acquire) > crate::now()
        && WINDOW.load(Ordering::Acquire) == h as usize
        && foreground() == Some(h as usize)
}
unsafe extern "system" fn procedure(h: H, m: u32, w: usize, l: isize) -> isize {
    if m == 8
        || (m == 0x1c && w == 0)
        || (matches!(m, 0x100 | 0x104) && (reserved(w as u32) || w == 0x1b))
    {
        // Console/reload keys are consumed by ViceHook before plugin callbacks.
        // Escape is handled by the keyboard state machine, including capture.
        if w != 0x1b || !matches!(m, 0x100 | 0x104) {
            UNTIL.store(0, Ordering::Release);
            INTERRUPTED.store(
                if m == 8 {
                    1
                } else if m == 0x1c {
                    2
                } else {
                    3
                },
                Ordering::Release,
            );
        }
    }
    if active(h) {
        if m == 0xff {
            // GetRawInputData requires at least DWORD-aligned storage.
            let mut storage = RawBuffer([0; 48]);
            let b = &mut storage.0;
            let mut len = 48;
            let n = unsafe { GetRawInputData(l as H, 0x10000003, b.as_mut_ptr(), &mut len, 24) };
            if n == 40 && u32::from_le_bytes(b[0..4].try_into().unwrap()) == 1 {
                let key = u16::from_le_bytes(b[30..32].try_into().unwrap());
                let flags = u16::from_le_bytes(b[26..28].try_into().unwrap());
                if flags & 1 == 0 && reserved(u32::from(key)) {
                    UNTIL.store(0, Ordering::Release);
                    INTERRUPTED.store(4, Ordering::Release);
                }
            }
            if POINTER.load(Ordering::Acquire)
                && n == 48
                && u32::from_le_bytes(b[0..4].try_into().unwrap()) == 0
                && u16::from_le_bytes(b[24..26].try_into().unwrap()) & 1 == 0
            {
                let x = i32::from_le_bytes(b[36..40].try_into().unwrap());
                let y = i32::from_le_bytes(b[40..44].try_into().unwrap());
                DX.fetch_add(x.clamp(-8192, 8192), Ordering::Relaxed);
                DY.fetch_add(y.clamp(-8192, 8192), Ordering::Relaxed);
                RAW.store(1, Ordering::Release);
                let buttons = u16::from_le_bytes(b[28..30].try_into().unwrap());
                if buttons & 1 != 0 {
                    if crate::menu::DEBUG.load(Ordering::Relaxed) {
                        RAW_DOWN.fetch_add(1, Ordering::Relaxed);
                    }
                    button(true);
                }
                if buttons & 2 != 0 {
                    button(false);
                }
            }
            // Foreground WM_INPUT requires DefWindowProc cleanup even when consumed.
            return unsafe { DefWindowProcW(h, m, w, l) };
        }
        if (0x200..=0x20e).contains(&m) {
            if m == 0x201 && POINTER.load(Ordering::Acquire) {
                if crate::menu::DEBUG.load(Ordering::Relaxed) {
                    WINDOW_DOWN.fetch_add(1, Ordering::Relaxed);
                }
                button(true);
            }
            if m == 0x202 && POINTER.load(Ordering::Acquire) {
                button(false);
            }
            return 0;
        }
        if matches!(m, 0x100..=0x109) && !(m == 0x104 && matches!(w, 0x09 | 0x73)) {
            return 0;
        }
    }
    let prev = PREVIOUS.load(Ordering::Acquire);
    if prev == 0 {
        unsafe { DefWindowProcW(h, m, w, l) }
    } else {
        unsafe { CallWindowProcW(prev, h, m, w, l) }
    }
}
pub fn install(h: usize) -> bool {
    if CONFLICT.load(Ordering::Acquire) {
        return false;
    }
    if WINDOW.load(Ordering::Acquire) == h {
        return healthy();
    }
    if WINDOW.load(Ordering::Acquire) != 0 {
        return false;
    } // Window replacement: fail closed.
    let old = unsafe { GetWindowLongPtrW(h as H, -4) };
    if old == 0 || old as usize == procedure as *const () as usize {
        return false;
    }
    PREVIOUS.store(old as usize, Ordering::Release);
    WINDOW.store(h, Ordering::Release);
    unsafe { SetLastError(0) };
    let actual = unsafe { SetWindowLongPtrW(h as H, -4, procedure as *const () as isize) };
    if actual == 0 && unsafe { GetLastError() } != 0 {
        WINDOW.store(0, Ordering::Release);
        return false;
    }
    if actual != old {
        CONFLICT.store(true, Ordering::Release);
        PREVIOUS.store(actual as usize, Ordering::Release);
        crate::log("Window procedure changed during installation; settings disabled");
        return false;
    }
    crate::debug_log!("Settings mouse input: chained game-window procedure installed");
    true
}
pub fn healthy() -> bool {
    let h = WINDOW.load(Ordering::Acquire);
    !CONFLICT.load(Ordering::Acquire)
        && h != 0
        && unsafe { GetWindowLongPtrW(h as H, -4) } as usize == procedure as *const () as usize
}
pub fn capture(on: bool) {
    capture_mode(on, true);
}
pub fn keyboard_capture(on: bool) {
    capture_mode(on, false);
}
fn capture_mode(on: bool, mouse: bool) {
    POINTER.store(on && mouse, Ordering::Release);
    UNTIL.store(if on { crate::now() + 200 } else { 0 }, Ordering::Release);
    if !on {
        DX.store(0, Ordering::Relaxed);
        DY.store(0, Ordering::Relaxed);
        CLICK.store(0, Ordering::Relaxed);
        RAW.store(0, Ordering::Relaxed);
        LEFT.store(false, Ordering::Release);
    }
}
pub fn aspect() -> f32 {
    let mut r = Rect::default();
    if unsafe { GetClientRect(WINDOW.load(Ordering::Acquire) as H, &mut r) } == 0 {
        return 1.0;
    }
    (r.bottom - r.top).max(1) as f32 / (r.right - r.left).max(1) as f32
}
pub fn mouse(position: &mut [f32; 2]) -> (bool, f32) {
    let h = WINDOW.load(Ordering::Acquire) as H;
    let mut r = Rect::default();
    if unsafe { GetClientRect(h, &mut r) } == 0 {
        return (false, 1.0);
    }
    let width = (r.right - r.left).max(1) as f32;
    let height = (r.bottom - r.top).max(1) as f32;
    let x = DX.swap(0, Ordering::Relaxed);
    let y = DY.swap(0, Ordering::Relaxed);
    if RAW.load(Ordering::Acquire) != 0 {
        position[0] = (position[0] + x as f32 / width).clamp(0.0, 1.0);
        position[1] = (position[1] + y as f32 / height).clamp(0.0, 1.0)
    } else {
        let mut p = Point::default();
        if unsafe { GetCursorPos(&mut p) } != 0 && unsafe { ScreenToClient(h, &mut p) } != 0 {
            *position = [p.x as f32 / width, p.y as f32 / height]
        }
    }
    (CLICK.swap(0, Ordering::AcqRel) != 0, height / width)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: H,
            menu: H,
            instance: H,
            param: H,
        ) -> H;
        fn DestroyWindow(h: H) -> i32;
    }
    #[test]
    fn keyboard_capture_does_not_enable_menu_pointer_and_reserved_keys_are_dynamic() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        capture(true);
        assert!(POINTER.load(Ordering::Acquire));
        keyboard_capture(true);
        assert!(!POINTER.load(Ordering::Acquire));
        assert!(UNTIL.load(Ordering::Acquire) > crate::now());
        set_reserved(0x75, 0x76);
        assert!(reserved(0x75) && reserved(0x76));
        assert!(!reserved(0xc0));
        set_reserved(0, 0);
        assert!(!reserved(0));
        set_reserved(0xc0, 0x2d);
        capture(false);
        assert!(!POINTER.load(Ordering::Acquire));
    }
    #[test]
    fn diagnostic_gating_preserves_live_mouse_edges() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        capture(false);
        let raw = RAW_DOWN.load(Ordering::Relaxed);
        let edges = EDGES.load(Ordering::Relaxed);
        crate::menu::DEBUG.store(false, Ordering::Relaxed);
        relay(2, 3, 1);
        assert_eq!(CLICK.swap(0, Ordering::AcqRel), 1);
        assert_eq!(RAW_DOWN.load(Ordering::Relaxed), raw);
        assert_eq!(EDGES.load(Ordering::Relaxed), edges);
        relay(0, 0, 2);
        crate::menu::DEBUG.store(true, Ordering::Relaxed);
        relay(2, 3, 1);
        assert_eq!(CLICK.swap(0, Ordering::AcqRel), 1);
        assert_eq!(RAW_DOWN.load(Ordering::Relaxed), raw + 1);
        assert_eq!(EDGES.load(Ordering::Relaxed), edges + 1);
        crate::menu::DEBUG.store(false, Ordering::Relaxed);
        capture(false);
    }
    #[test]
    fn many_raw_and_window_edges_and_drain_discard() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        capture(false);
        for _ in 0..200 {
            relay(2, 3, 1);
            button(true); // companion window down for the same held button
            assert_eq!(CLICK.swap(0, Ordering::AcqRel), 1);
            button(true);
            assert_eq!(CLICK.load(Ordering::Acquire), 0);
            relay(0, 0, 2);
            button(false);
        }
        relay(7, 8, 1);
        discard_pending();
        assert_eq!(CLICK.load(Ordering::Acquire), 0);
        assert_eq!(DX.load(Ordering::Relaxed), 0);
        assert_eq!(DY.load(Ordering::Relaxed), 0);
        button(true); // held click cannot be rearmed during drain
        assert_eq!(CLICK.load(Ordering::Acquire), 0);
        relay(0, 0, 2);
        button(true);
        assert_eq!(CLICK.swap(0, Ordering::AcqRel), 1);
        capture(false);
    }
    #[test]
    fn hidden_owned_window_chain_pass_through_conflict_and_button_edges() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
        let h = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                32,
                32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!h.is_null());
        let old = unsafe { GetWindowLongPtrW(h, -4) };
        assert!(install(h as usize));
        assert!(healthy());
        capture(false);
        let expected = unsafe { CallWindowProcW(old as usize, h, 0, 0, 0) };
        assert_eq!(unsafe { procedure(h, 0, 0, 0) }, expected);
        // No real input injected; only the internal duplicate-message edge filter.
        button(true);
        button(true);
        assert_eq!(CLICK.swap(0, Ordering::AcqRel), 1);
        button(true);
        assert_eq!(CLICK.load(Ordering::Acquire), 0);
        button(false);
        button(true);
        assert_eq!(CLICK.swap(0, Ordering::AcqRel), 1);
        capture(false);
        unsafe { SetWindowLongPtrW(h, -4, old) };
        assert!(!healthy());
        assert_ne!(unsafe { DestroyWindow(h) }, 0);
        WINDOW.store(0, Ordering::Release);
        PREVIOUS.store(0, Ordering::Release);
    }
}

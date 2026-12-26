//! Chained game-window input interception.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
type H = *mut c_void;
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
static CONFLICT: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: AtomicUsize = AtomicUsize::new(0);
pub fn interrupted() -> Option<&'static str> {
    match INTERRUPTED.swap(0, Ordering::AcqRel) {
        1 => Some("WM_KILLFOCUS"),
        2 => Some("WM_ACTIVATEAPP inactive"),
        3 => Some("console/reload window key"),
        4 => Some("console/reload raw key"),
        _ => None,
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
fn raw_keyboard(bytes: u32, packet: &[u8; 48]) -> bool {
    bytes == 40 && u32::from_le_bytes(packet[..4].try_into().unwrap()) == 1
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
            if raw_keyboard(n, b) {
                let key = u16::from_le_bytes(b[30..32].try_into().unwrap());
                let flags = u16::from_le_bytes(b[26..28].try_into().unwrap());
                if flags & 1 == 0 && reserved(u32::from(key)) {
                    UNTIL.store(0, Ordering::Release);
                    INTERRUPTED.store(4, Ordering::Release);
                }
                // Only consume raw keyboard packets. Forward other devices unchanged.
                return unsafe { DefWindowProcW(h, m, w, l) };
            }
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
    crate::debug_log!("Settings keyboard input: chained game-window procedure installed");
    true
}
pub fn healthy() -> bool {
    let h = WINDOW.load(Ordering::Acquire);
    !CONFLICT.load(Ordering::Acquire)
        && h != 0
        && unsafe { GetWindowLongPtrW(h as H, -4) } as usize == procedure as *const () as usize
}
pub fn capture(on: bool) {
    UNTIL.store(if on { crate::now() + 200 } else { 0 }, Ordering::Release);
}
pub fn aspect() -> f32 {
    let mut r = Rect::default();
    if unsafe { GetClientRect(WINDOW.load(Ordering::Acquire) as H, &mut r) } == 0 {
        return 1.0;
    }
    (r.bottom - r.top).max(1) as f32 / (r.right - r.left).max(1) as f32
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
    fn only_complete_keyboard_packets_are_consumed() {
        let mut packet = [0; 48];
        assert!(!raw_keyboard(48, &packet));
        assert!(!raw_keyboard(40, &packet));
        packet[0] = 2;
        assert!(!raw_keyboard(40, &packet));
        packet[0] = 1;
        assert!(!raw_keyboard(u32::MAX, &packet));
        assert!(!raw_keyboard(39, &packet));
        assert!(raw_keyboard(40, &packet));
    }
    #[test]
    fn keyboard_capture_expires_and_reserved_keys_are_dynamic() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        capture(true);
        assert!(UNTIL.load(Ordering::Acquire) > crate::now());
        set_reserved(0x75, 0x76);
        assert!(reserved(0x75) && reserved(0x76));
        assert!(!reserved(0xc0));
        set_reserved(0, 0);
        assert!(!reserved(0));
        set_reserved(0xc0, 0x2d);
        capture(false);
        assert_eq!(UNTIL.load(Ordering::Acquire), 0);
    }
    #[test]
    fn hidden_owned_window_chain_pass_through_conflict() {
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
        unsafe { SetWindowLongPtrW(h, -4, old) };
        assert!(!healthy());
        assert_ne!(unsafe { DestroyWindow(h) }, 0);
        WINDOW.store(0, Ordering::Release);
        PREVIOUS.store(0, Ordering::Release);
    }
}

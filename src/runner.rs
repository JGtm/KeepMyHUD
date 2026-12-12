//! Exact VODKA 0.6.3 raw-input boundary. No camera/setting/UI-flag writes.
use std::ffi::c_void;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};
static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static PACKETS: AtomicU64 = AtomicU64::new(0);
static MOTION: AtomicU64 = AtomicU64::new(0);
struct Capture {
    until: u64,
    started: u64,
}
static CAPTURE: Mutex<Capture> = Mutex::new(Capture {
    until: 0,
    started: 0,
});
const REGIONS: [(usize, usize, u64); 4] = [
    (0x68d620, 1018, 0x57a3529fd55b96a3),
    (0x6af730, 604, 0x847bd91acd65c4d9),
    (0x74d8d0, 2104, 0x66e8b4fd2453f337),
    (0x6affa0, 243, 0x2d352fd2f9f75292),
];
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}
#[repr(align(8))]
struct Buffer([u8; 48]);
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawDevice {
    page: u16,
    usage: u16,
    flags: u32,
    target: usize,
}
#[link(name = "user32")]
unsafe extern "system" {
    fn GetRegisteredRawInputDevices(devices: *mut RawDevice, count: *mut u32, size: u32) -> u32;
    fn GetClassNameW(h: *mut c_void, name: *mut u16, size: i32) -> i32;
    fn GetRawInputData(
        h: *mut c_void,
        command: u32,
        data: *mut u8,
        size: *mut u32,
        header: u32,
    ) -> u32;
}
fn known_raw_owner() -> bool {
    let mut devices = [RawDevice::default(); 16];
    let mut count = 16;
    let n = unsafe { GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, 16) };
    if n == u32::MAX || n > 16 {
        return false;
    }
    devices[..n as usize].iter().any(|d| {
        if d.page != 1 || d.usage != 2 {
            return false;
        }
        if d.target == 0 || crate::window::owner() == Some(d.target) {
            return true;
        }
        let mut class = [0u16; 96];
        let n = unsafe { GetClassNameW(d.target as _, class.as_mut_ptr(), 96) };
        n > 0 && String::from_utf16_lossy(&class[..n as usize]) == "VodkaRawMouseInput"
    })
}

pub fn install() -> bool {
    if !crate::input::runner_063() {
        crate::log(
            "Runner source capture requires exact VODKA 0.6.3; no address transfer to other releases",
        );
        return false;
    }
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    for (rva, len, hash) in REGIONS {
        let mut code = vec![0; len];
        if crate::read_bytes(base + rva, &mut code).is_none()
            || code.iter().fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
            }) != hash
        {
            crate::log(&format!(
                "Runner input boundary unavailable: exact 0.6.3 code mismatch at +{rva:x}"
            ));
            return false;
        }
    }
    let mut original = std::ptr::null_mut();
    let target = (base + 0x68d620) as *mut c_void;
    unsafe {
        let status = crate::MH_CreateHook(target, raw as *const () as _, &mut original);
        if status != 0 || original.is_null() {
            crate::log(&format!(
                "Runner raw hook conflict/create error={status}; menu unavailable"
            ));
            return false;
        }
        ORIGINAL.store(original as usize, Ordering::Release);
        BASE.store(base, Ordering::Release);
        if crate::MH_QueueEnableHook(target) != 0 || crate::MH_ApplyQueued() != 0 {
            crate::MH_DisableHook(target);
            // A raw-input thread may already be inside this detour. Keep its
            // trampoline allocated until process exit, even on activation error.
            BASE.store(0, Ordering::Release);
            return false;
        }
    }
    crate::log(
        "Runner raw source hook installed at VODKA 0.6.3+68d620; original discard_raw verified; no runner settings changed",
    );
    true
}
fn flush(base: usize) {
    // Original routine owns LATCH -> FrameWarp POSE lock ordering and advances
    // FrameWarp's consumed watermark/generation. It has no parameters or return.
    let f: unsafe extern "system" fn() = unsafe { std::mem::transmute(base + 0x6af730) };
    unsafe { f() };
    // Source-proven AtomicPair STICK_DELTA, identical atomic drain to the runner.
    // Excluded from raw_input writers by CAPTURE; concurrent readers are atomic.
    unsafe { &*((base + 0x42e22a0) as *const AtomicU64) }.swap(0, Ordering::AcqRel);
}
// A closed menu may finish its existing lease, but must never acquire again.
fn drain_deadline(until: u64, now: u64) -> Option<u64> {
    (until > now).then_some(now + 200)
}
pub fn drain() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    let mut state = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(until) = drain_deadline(state.until, crate::now()) {
        state.until = until;
        true
    } else {
        if state.until != 0 {
            flush(base);
            state.until = 0;
            crate::debug_log!("Runner drain ended: existing capture expired; no reacquisition");
        }
        false
    }
}
pub fn capture(on: bool) -> Result<bool, &'static str> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return Err("runner input hook unavailable");
    }
    let mut state = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    let now = crate::now();
    if !on {
        if state.until != 0 {
            flush(base);
            state.until = 0;
            crate::debug_log!(
                "Runner capture released: raw_packets={} motion_packets={}; buffers/latch/FrameWarp flushed",
                PACKETS.load(Ordering::Relaxed),
                MOTION.load(Ordering::Relaxed)
            );
            if crate::menu::DEBUG.load(Ordering::Relaxed) {
                let (calls, returns) = crate::input::counts();
                crate::log(&format!(
                    "Control SDK cumulative calls={calls} returned={returns}; Attack/Aim only, no void-native body acknowledgement"
                ));
            }
        }
        return Ok(false);
    }
    // No guessed transfer to legacy/positional stick mode. Alt used as a hotkey
    // may briefly route the stick; block new raw counts while it settles, and
    // permit drawing only when NativeAim is the active unambiguous source.
    if crate::read::<usize>(base + 0x42e22f0) != Some(crate::BASE.load(Ordering::Acquire)) {
        return Err("NativeAim inactive/unknown; legacy mouse backend not enabled by this build");
    }
    if !known_raw_owner() {
        return Err(
            "raw mouse registration belongs to an unverified input backend; settings capture declined",
        );
    }
    if state.until == 0 || state.until <= now {
        flush(base);
        state.started = now;
        if crate::menu::DEBUG.load(Ordering::Relaxed) {
            PACKETS.store(0, Ordering::Relaxed);
            MOTION.store(0, Ordering::Relaxed);
        }
        crate::debug_log!(
            "Runner capture acquired: NativeAim; captured={:?} routed={:?} override={:?} look_locked={:?} framewarp={:?}",
            crate::read::<u8>(base + 0x42e2328),
            crate::read::<u8>(base + 0x42e22b8),
            crate::read::<u8>(base + 0x42e22e9),
            crate::read::<u8>(base + 0x42e22e8),
            crate::read::<u8>(base + 0x42e2358)
        );
    }
    state.until = now + 200;
    let routed = crate::read::<u8>(base + 0x42e22b8) != Some(0)
        || crate::read::<u8>(base + 0x42e22e9) != Some(0);
    if routed {
        if now.saturating_sub(state.started) > 250 {
            return Err("positional Right-Stick input active; settings capture declined");
        }
        return Ok(false);
    }
    // Let the original camera consume any in-flight pre-acquisition frame, with
    // no new raw input admitted. Nothing is drawn during this short acquisition.
    Ok(now.saturating_sub(state.started) >= 60)
}
unsafe extern "system" fn raw(handle: isize) {
    let mut state = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    let base = BASE.load(Ordering::Acquire);
    let active = state.until > crate::now()
        && crate::window::foreground().is_some_and(|h| crate::window::owner() == Some(h));
    unsafe { dispatch(&mut state, base, handle, active) };
}
unsafe fn dispatch(state: &mut Capture, base: usize, handle: isize, active: bool) {
    if active {
        let mut buffer = Buffer([0; 48]);
        let mut len = 48;
        let n = unsafe {
            GetRawInputData(handle as _, 0x10000003, buffer.0.as_mut_ptr(), &mut len, 24)
        };
        if let Some((dx, dy, buttons)) = packet(n, &buffer.0) {
            crate::window::relay(dx, dy, buttons);
            if crate::menu::DEBUG.load(Ordering::Relaxed) {
                PACKETS.fetch_add(1, Ordering::Relaxed);
                if dx != 0 || dy != 0 {
                    MOTION.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        // Caller still performs DefWindowProc cleanup. Runner raw_input (including
        // RAW_DELTA/STICK_DELTA and FrameWarp record_mouse_counts) is not executed.
        return;
    }
    if state.until != 0 {
        flush(base);
        state.until = 0;
    }
    let f: unsafe extern "system" fn(isize) =
        unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    // Serialize the entire original invocation with acquisition/release. A raw
    // packet already read can never be added after a boundary flush.
    unsafe { f(handle) };
}
fn packet(n: u32, b: &[u8; 48]) -> Option<(i32, i32, u16)> {
    if n != 48
        || u32::from_le_bytes(b[0..4].try_into().unwrap()) != 0
        || u16::from_le_bytes(b[24..26].try_into().unwrap()) & 1 != 0
    {
        return None;
    }
    Some((
        i32::from_le_bytes(b[36..40].try_into().unwrap()),
        i32::from_le_bytes(b[40..44].try_into().unwrap()),
        u16::from_le_bytes(b[28..30].try_into().unwrap()),
    ))
}
#[cfg(test)]
pub fn test_trampoline() {
    static ARG: AtomicUsize = AtomicUsize::new(0);
    #[inline(never)]
    unsafe extern "system" fn original(handle: isize) {
        ARG.store(handle as usize, Ordering::Release);
    }
    let target = original as *const () as *mut c_void;
    let mut trampoline = std::ptr::null_mut();
    unsafe {
        assert_eq!(
            crate::MH_CreateHook(target, raw as *const () as _, &mut trampoline),
            0
        );
        ORIGINAL.store(trampoline as usize, Ordering::Release);
        assert_eq!(crate::MH_QueueEnableHook(target), 0);
        assert_eq!(crate::MH_ApplyQueued(), 0);
        let invoke: unsafe extern "system" fn(isize) =
            std::mem::transmute(std::hint::black_box(target));
        invoke(12345);
        assert_eq!(ARG.load(Ordering::Acquire), 12345);
        assert_eq!(crate::MH_DisableHook(target), 0);
        assert_eq!(crate::MH_RemoveHook(target), 0);
    }
    ORIGINAL.store(0, Ordering::Release);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drain_refreshes_only_existing_unexpired_capture() {
        assert_eq!(drain_deadline(0, 100), None);
        assert_eq!(drain_deadline(100, 100), None);
        assert_eq!(drain_deadline(99, 100), None);
        assert_eq!(drain_deadline(101, 100), Some(300));
    }
    #[test]
    fn captured_source_never_calls_runner_even_on_invalid_packet() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        static CALLED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn original(_: isize) {
            CALLED.fetch_add(1, Ordering::Relaxed);
        }
        ORIGINAL.store(original as *const () as usize, Ordering::Release);
        let mut state = Capture {
            until: 0,
            started: 0,
        };
        unsafe { dispatch(&mut state, 0, 0, true) };
        assert_eq!(CALLED.load(Ordering::Relaxed), 0);
        unsafe { dispatch(&mut state, 0, 0, false) };
        assert_eq!(CALLED.load(Ordering::Relaxed), 1);
        ORIGINAL.store(0, Ordering::Release);
    }
    #[test]
    fn raw_packet_layout_relative_only() {
        let mut b = [0; 48];
        b[36..40].copy_from_slice(&12i32.to_le_bytes());
        b[40..44].copy_from_slice(&(-7i32).to_le_bytes());
        b[28..30].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(packet(48, &b), Some((12, -7, 1)));
        assert!(packet(u32::MAX, &b).is_none());
        b[24] = 1;
        assert!(packet(48, &b).is_none());
        b[24] = 0;
        b[0] = 1;
        assert!(packet(48, &b).is_none());
    }
    #[test]
    fn original_raw_invocation_and_transition_share_one_boundary() {
        use std::sync::atomic::AtomicBool;
        let _serial = crate::TEST_STATE.lock().unwrap();
        static ENTERED: AtomicBool = AtomicBool::new(false);
        static RELEASE: AtomicBool = AtomicBool::new(false);
        unsafe extern "system" fn original(_: isize) {
            ENTERED.store(true, Ordering::Release);
            while !RELEASE.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
        }
        ORIGINAL.store(original as *const () as usize, Ordering::Release);
        let thread = std::thread::spawn(|| unsafe { raw(0) });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !ENTERED.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let blocked = CAPTURE.try_lock().is_err();
        RELEASE.store(true, Ordering::Release);
        thread.join().unwrap();
        assert!(blocked);
        assert!(CAPTURE.try_lock().is_ok());
        ORIGINAL.store(0, Ordering::Release);
    }
}

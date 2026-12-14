#![cfg(all(windows, target_arch = "x86_64"))]
macro_rules! debug_log {
    ($($arg:tt)*) => {
        if crate::menu::DEBUG.load(std::sync::atomic::Ordering::Relaxed) {
            crate::log(&format!($($arg)*));
        }
    };
}
pub(crate) use debug_log;
mod capabilities;
mod components;
mod config;
mod hotkey;
mod input;
mod menu;
mod navigation;
mod notification;
mod profile;
mod runner;
mod schema;
mod sdk;
mod stats;
mod window;
use std::ffi::c_void;
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
type Handle = *mut c_void;
type Keyboard = extern "C" fn(u32, u16, u8, i32, i32, i32, i32);
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut Handle) -> i32;
    fn GetProcAddress(module: Handle, name: *const u8) -> usize;
    fn GetModuleFileNameW(module: Handle, name: *mut u16, size: u32) -> u32;
    fn GetCurrentProcess() -> Handle;
    fn ReadProcessMemory(
        process: Handle,
        address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn GetTickCount64() -> u64;
    fn CreateThread(
        attributes: Handle,
        stack: usize,
        entry: unsafe extern "system" fn(Handle) -> u32,
        parameter: Handle,
        flags: u32,
        id: *mut u32,
    ) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn Sleep(ms: u32);
    fn DisableThreadLibraryCalls(module: Handle) -> i32;
}

#[link(name = "minhook", kind = "static")]
unsafe extern "system" {
    fn MH_Initialize() -> i32;
    fn MH_CreateHook(target: Handle, detour: Handle, original: *mut Handle) -> i32;
    fn MH_RemoveHook(target: Handle) -> i32;
    fn MH_QueueEnableHook(target: Handle) -> i32;
    fn MH_ApplyQueued() -> i32;
    fn MH_DisableHook(target: Handle) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Pad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    left_x: i16,
    left_y: i16,
    right_x: i16,
    right_y: i16,
}
impl Pad {
    fn unsafe_activity(self) -> bool {
        self.buttons & !0x300f != 0
            || self.left_trigger > 30
            || self.right_trigger > 30
            || [self.left_x, self.left_y]
                .into_iter()
                .any(|v| i32::from(v).abs() > 7849)
            || [self.right_x, self.right_y]
                .into_iter()
                .any(|v| i32::from(v).abs() > 8689)
    }
}
struct Api {
    register: unsafe extern "C" fn(Handle, extern "C" fn()),
    wait: unsafe extern "C" fn(u32),
    version: unsafe extern "C" fn() -> u32,
    hook_version: unsafe extern "C" fn() -> u32,
    base: unsafe extern "C" fn() -> Handle,
    keyboard: Option<unsafe extern "C" fn(Keyboard)>,
    block_input: Option<unsafe extern "C" fn(u32)>,
    draw_rect: Option<unsafe extern "C" fn(f32, f32, f32, f32, u32)>,
    draw_text: Option<unsafe extern "C" fn(*const i8, f32, f32, f32, u32, i32)>,
    native_exists: unsafe extern "C" fn(u64) -> i32,
    native_init: unsafe extern "C" fn(u64),
    native_push: unsafe extern "C" fn(u64),
    notification: Option<unsafe extern "C" fn(*const i8)>,
    native_call: unsafe extern "C" fn() -> *mut u64,
    get_pad: Option<unsafe extern "C" fn(*mut Pad) -> i32>,
    block_key: Option<unsafe extern "C" fn(i32)>,
    game_in_view: Option<unsafe extern "C" fn() -> i32>,
    hook_key: Option<unsafe extern "C" fn(i32) -> i32>,
}

impl Api {
    fn block(&self, flags: u32) {
        if let Some(block) = self.block_input {
            unsafe { block(flags) };
        }
    }
    fn menu_capabilities(&self, mouse: bool, controls: bool) -> capabilities::Capabilities {
        let keyboard = self.keyboard.is_some() && self.block_input.is_some();
        capabilities::Capabilities {
            hud: true,
            render: self.draw_rect.is_some() && self.draw_text.is_some(),
            keyboard,
            controller: keyboard && self.get_pad.is_some(),
            mouse: keyboard && mouse,
            controls,
        }
    }
}
static API: OnceLock<Api> = OnceLock::new();
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINALS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static ARMED: AtomicBool = AtomicBool::new(false);
// Bit 0 = ON, bits 1..5 = disabled elements, upper bits = generation.
static FEATURE: AtomicU64 = AtomicU64::new(0);
#[cfg(test)]
static TEST_STATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn now() -> u64 {
    unsafe { GetTickCount64() }
}

fn read<T: Copy + Default>(address: usize) -> Option<T> {
    let size = std::mem::size_of::<T>();
    if address < 0x10000 || address.checked_add(size)? > 0x7FFFFFFEFFFF {
        return None;
    }
    let mut value = T::default();
    let mut got = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            (&mut value as *mut T).cast(),
            size,
            &mut got,
        )
    };
    (ok != 0 && got == size).then_some(value)
}

fn read_bytes(address: usize, value: &mut [u8]) -> Option<()> {
    if address < 0x10000 || address.checked_add(value.len())? > 0x7FFFFFFEFFFF {
        return None;
    }
    let mut got = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            value.as_mut_ptr().cast(),
            value.len(),
            &mut got,
        )
    };
    (ok != 0 && got == value.len()).then_some(())
}

fn log(line: &str) {
    if let Some(path) = LOG_PATH.get()
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(f, "[{}] {line}", now());
    }
}

fn supported_hook_version(version: u32) -> bool {
    sdk::classify(version) != sdk::Compatibility::Unsupported
}

fn validate(api: &Api) -> Option<usize> {
    let base = unsafe { (api.base)() } as usize;
    if base == 0
        || unsafe { (api.version)() } != profile::BUILD
        || !supported_hook_version(unsafe { (api.hook_version)() })
    {
        return None;
    }
    let pe_offset = read::<u32>(base + 0x3c)? as usize;
    if !(0x40..=0x1000).contains(&pe_offset) || read::<u16>(base)? != 0x5a4d {
        return None;
    }
    let pe = base + pe_offset;
    if read::<u32>(pe)? != 0x4550
        || read::<u16>(pe + 4)? != 0x8664
        || read::<u32>(pe + 8)? != profile::BUILD
        || read::<u16>(pe + 24)? != 0x20b
        || read::<u32>(pe + 80)? as usize != profile::IMAGE_SIZE
    {
        return None;
    }
    for (rva, bytes) in profile::SIGNATURES {
        if read::<[u8; 32]>(base + rva) != Some(bytes) {
            log(&format!(
                "Signature conflict/mismatch at game+{rva:x}; inactive"
            ));
            return None;
        }
    }
    for (rva, len, expected) in profile::REGIONS {
        let mut bytes = vec![0u8; len];
        read_bytes(base + rva, &mut bytes)?;
        let hash = bytes.iter().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        });
        if hash != expected {
            log(&format!("Code region mismatch game+{rva:x}; inactive"));
            return None;
        }
    }
    for (rva, target) in profile::DISPATCH {
        if read::<usize>(base + rva) != Some(base + target) {
            return None;
        }
    }
    Some(base)
}

fn install(base: usize) -> bool {
    let detours = [
        components::evaluate as *const (),
        components::rule as *const (),
    ];
    unsafe {
        if MH_Initialize() != 0 {
            log("MinHook init failed; inactive");
            return false;
        }
        for i in 0..2 {
            let mut original = std::ptr::null_mut();
            let status = MH_CreateHook(
                (base + profile::TARGETS[i]) as Handle,
                detours[i] as Handle,
                &mut original,
            );
            if status != 0 || original.is_null() {
                for r in &profile::TARGETS[..i] {
                    MH_RemoveHook((base + r) as Handle);
                }
                log(&format!(
                    "Hook create failed index={i} status={status}; inactive"
                ));
                return false;
            }
            ORIGINALS[i].store(original as usize, Ordering::Release);
        }
        if validate(API.get().unwrap()) != Some(base) {
            for r in profile::TARGETS {
                MH_RemoveHook((base + r) as Handle);
            }
            log("Concurrent profile/conflict check failed; inactive");
            return false;
        }
        let queued = profile::TARGETS
            .iter()
            .all(|r| MH_QueueEnableHook((base + r) as Handle) == 0);
        if !queued || MH_ApplyQueued() != 0 {
            for r in profile::TARGETS {
                MH_DisableHook((base + r) as Handle);
            }
            log("Hook activation failed; pass-through only");
            return false;
        }
    }
    true
}

extern "C" fn keyboard(key: u32, _: u16, _: u8, _: i32, _: i32, was_down: i32, is_up: i32) {
    if ARMED.load(Ordering::Acquire) {
        menu::keyboard(key, was_down != 0, is_up != 0);
    }
}
extern "C" fn script_main() {
    let api = API.get().unwrap();
    let Some(base) = validate(api) else {
        log("Unsupported build/profile; no hooks installed");
        return;
    };
    log(&format!(
        "ViceHook SDK version=0x{:06x}; game build={}",
        unsafe { (api.hook_version)() },
        profile::BUILD
    ));
    BASE.store(base, Ordering::Release);
    if !install(base) {
        return;
    }
    let Some(parent) = LOG_PATH.get().and_then(|p| p.parent()) else {
        return;
    };
    menu::init(parent.join("KeepMyHUD.ini"));
    let gate_ready = menu::ready(api);
    let controls = input::controls_ready(api);
    let keyboard_available = api.keyboard.is_some() && api.block_input.is_some();
    let rendering_available = api.draw_rect.is_some() && api.draw_text.is_some();
    let mouse = rendering_available
        && keyboard_available
        && controls
        && input::supported(api)
        && runner::install();
    let caps = api.menu_capabilities(mouse, controls);
    menu::set_capabilities(caps);
    if !caps.menu() {
        log(
            "Settings unavailable: rendering/navigation SDK capability missing; HUD remains usable",
        );
    }
    if !gate_ready {
        log("Settings unavailable: required gameplay gate natives missing; HUD remains usable");
    }
    log(&format!(
        "Menu capabilities: hud={} render={} keyboard={} controller={} mouse={}",
        caps.hud, caps.render, caps.keyboard, caps.controller, caps.mouse
    ));
    ARMED.store(true, Ordering::Release);
    if let Some(register) = api.keyboard {
        unsafe { register(keyboard) };
    }
    log(
        "KeepMyHUD 1.0.1 ready; individual HUD options; two UI-rule hooks; settings use ViceHook drawing and chained window input",
    );
    let mut previous = FEATURE.load(Ordering::Acquire);
    let mut report_at = now().saturating_add(60_000);
    loop {
        menu::tick(api, caps.menu() && gate_ready);
        if menu::DEBUG.load(Ordering::Relaxed) {
            let stamp = FEATURE.load(Ordering::Acquire);
            if stamp != previous || now() >= report_at {
                stats::summary();
                report_at = now().saturating_add(60_000);
            }
            previous = stamp;
        }
        unsafe { (api.wait)(0) };
    }
}

fn resolve(module: Handle) -> Option<Api> {
    let mut api = resolve_with(|name| unsafe { GetProcAddress(module, name.as_ptr()) })?;
    macro_rules! optional {
        ($name:literal,$ty:ty) => {{
            let p = unsafe { GetProcAddress(module, concat!($name, "\0").as_ptr()) };
            if p == 0 {
                None
            } else {
                Some(unsafe { std::mem::transmute::<usize, $ty>(p) })
            }
        }};
    }
    api.get_pad = optional!("getPadState", unsafe extern "C" fn(*mut Pad) -> i32);
    api.block_key = optional!("blockGameKey", unsafe extern "C" fn(i32));
    api.game_in_view = optional!("gameInView", unsafe extern "C" fn() -> i32);
    api.hook_key = optional!("getHookKey", unsafe extern "C" fn(i32) -> i32);
    Some(api)
}
fn resolve_with(mut address: impl FnMut(&'static [u8]) -> usize) -> Option<Api> {
    macro_rules! export {
        ($name:literal, $ty:ty) => {{
            let p = address(concat!($name, "\0").as_bytes());
            if p == 0 {
                log(concat!("Required SDK export missing: ", $name));
                return None;
            }
            unsafe { std::mem::transmute::<usize, $ty>(p) }
        }};
    }
    macro_rules! menu_export {
        ($name:literal,$ty:ty) => {{
            let p = address(concat!($name, "\0").as_bytes());
            if p == 0 {
                None
            } else {
                Some(unsafe { std::mem::transmute::<usize, $ty>(p) })
            }
        }};
    }
    Some(Api {
        register: export!(
            "scriptRegister",
            unsafe extern "C" fn(Handle, extern "C" fn())
        ),
        wait: export!("scriptWait", unsafe extern "C" fn(u32)),
        version: export!("getGameVersion", unsafe extern "C" fn() -> u32),
        hook_version: export!("getHookVersion", unsafe extern "C" fn() -> u32),
        base: export!("getGameBase", unsafe extern "C" fn() -> Handle),
        keyboard: menu_export!("keyboardHandlerRegister", unsafe extern "C" fn(Keyboard)),
        block_input: menu_export!("blockGameInput", unsafe extern "C" fn(u32)),
        draw_rect: menu_export!("drawRect", unsafe extern "C" fn(f32, f32, f32, f32, u32)),
        draw_text: menu_export!(
            "drawText",
            unsafe extern "C" fn(*const i8, f32, f32, f32, u32, i32)
        ),
        native_exists: export!("nativeExists", unsafe extern "C" fn(u64) -> i32),
        native_init: export!("nativeInit", unsafe extern "C" fn(u64)),
        native_push: export!("nativePush64", unsafe extern "C" fn(u64)),
        notification: menu_export!("showNotification", unsafe extern "C" fn(*const i8)),
        native_call: export!("nativeCall", unsafe extern "C" fn() -> *mut u64),
        get_pad: None,
        block_key: None,
        game_in_view: None,
        hook_key: None,
    })
}

unsafe extern "system" fn startup(module: Handle) -> u32 {
    let mut filename = [0u16; 32768];
    let n = unsafe { GetModuleFileNameW(module, filename.as_mut_ptr(), filename.len() as u32) };
    if n > 0 && (n as usize) < filename.len() {
        let path = PathBuf::from(String::from_utf16_lossy(&filename[..n as usize]));
        if let Some(parent) = path.parent() {
            let _ = LOG_PATH.set(parent.join("KeepMyHUD.log"));
        }
    }
    let Some(path) = LOG_PATH.get() else {
        return 0;
    };
    if std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .is_err()
    {
        return 0;
    }
    log("KeepMyHUD 1.0.1 startup; individual HUD settings and INI");
    let mut pinned = std::ptr::null_mut();
    if unsafe { GetModuleHandleExW(5, startup as *const () as *const u16, &mut pinned) } == 0 {
        log("Cannot pin KeepMyHUD; inactive");
        return 0;
    }
    let name: Vec<u16> = "ViceHook.dll".encode_utf16().chain(Some(0)).collect();
    for _ in 0..600 {
        let mut vh = std::ptr::null_mut();
        if unsafe { GetModuleHandleExW(1, name.as_ptr(), &mut vh) } != 0 {
            let Some(api) = resolve(vh) else {
                log("Required SDK export missing; inactive");
                return 0;
            };
            let version = unsafe { (api.hook_version)() };
            match sdk::classify(version) {
                sdk::Compatibility::Unsupported => {
                    log(&format!(
                        "ViceHook SDK 0x{version:06x} outside reviewed legacy / 0.9.x patch family; inactive"
                    ));
                    return 0;
                }
                sdk::Compatibility::UnreviewedPatch => log(&format!(
                    "Warning: ViceHook SDK 0x{version:06x} is an unreviewed 0.9.x patch; core exports resolved, menu capabilities probed; ABI/semantics not individually verified; compatibility provisional"
                )),
                sdk::Compatibility::Reviewed => log(&format!(
                    "ViceHook SDK 0x{version:06x}: reviewed contract; core exports resolved; menu capabilities probed; source review is not an in-game test"
                )),
            }
            if API.set(api).is_ok() {
                unsafe { (API.get().unwrap().register)(module, script_main) };
            }
            return 0;
        }
        unsafe { Sleep(100) };
    }
    log("ViceHook unavailable after 60 s; inactive");
    0
}

#[unsafe(no_mangle)]
/// # Safety
/// Called only by the Windows loader with a valid module handle and reason.
pub unsafe extern "system" fn DllMain(module: Handle, reason: u32, _: Handle) -> i32 {
    if reason == 1 {
        unsafe {
            DisableThreadLibraryCalls(module);
            let thread = CreateThread(
                std::ptr::null_mut(),
                0,
                startup,
                module,
                0,
                std::ptr::null_mut(),
            );
            if !thread.is_null() {
                CloseHandle(thread);
            }
        }
    }
    1
}

#[cfg(test)]
mod release_tests {
    use super::*;
    #[test]
    fn diagnostics_are_lazy_and_publication_is_idempotent() {
        let _serial = TEST_STATE.lock().unwrap();
        let mut evaluated = 0;
        menu::DEBUG.store(false, Ordering::Relaxed);
        crate::debug_log!("{}", {
            evaluated += 1;
            "expensive diagnostic"
        });
        assert_eq!(evaluated, 0);
        menu::DEBUG.store(true, Ordering::Relaxed);
        crate::debug_log!("{}", {
            evaluated += 1;
            "expensive diagnostic"
        });
        assert_eq!(evaluated, 1);
        menu::DEBUG.store(false, Ordering::Relaxed);
        menu::publish(true, 31);
        let on = FEATURE.load(Ordering::Acquire);
        menu::publish(true, 31);
        assert_eq!(FEATURE.load(Ordering::Acquire), on);
        menu::publish(false, 31);
        menu::publish(true, 31);
        assert_ne!(FEATURE.load(Ordering::Acquire), on); // retain OFF/ON ABA invalidation
    }
}

#[cfg(test)]
mod sdk_export_tests {
    use super::*;
    #[test]
    fn optional_menu_capabilities_do_not_disable_hud() {
        unsafe extern "C" fn stub() {}
        let ptr = stub as *const () as usize;
        let full = resolve_with(|_| ptr).unwrap();
        let c = full.menu_capabilities(false, false);
        assert!(c.hud && c.render && c.keyboard && c.menu() && !c.mouse && !c.controller);
        for missing in [
            b"drawRect\0".as_slice(),
            b"drawText\0",
            b"keyboardHandlerRegister\0",
            b"blockGameInput\0",
        ] {
            let api = resolve_with(|n| if n == missing { 0 } else { ptr }).unwrap();
            assert!(api.menu_capabilities(false, false).hud);
            assert!(!api.menu_capabilities(false, false).menu());
        }
        let no_toast = resolve_with(|n| if n == b"showNotification\0" { 0 } else { ptr }).unwrap();
        assert!(no_toast.menu_capabilities(false, false).menu());
    }
    #[test]
    fn pad_layout_and_non_navigation_safety() {
        assert_eq!(std::mem::size_of::<Pad>(), 12);
        assert_eq!(std::mem::offset_of!(Pad, left_trigger), 2);
        assert_eq!(std::mem::offset_of!(Pad, left_x), 4);
        assert_eq!(std::mem::offset_of!(Pad, right_y), 10);
        assert!(
            !Pad {
                buttons: 0x300f,
                ..Pad::default()
            }
            .unsafe_activity()
        );
        assert!(
            Pad {
                buttons: 0x4000,
                ..Pad::default()
            }
            .unsafe_activity()
        );
        assert!(
            Pad {
                left_trigger: 31,
                ..Pad::default()
            }
            .unsafe_activity()
        );
        assert!(
            Pad {
                right_x: i16::MIN,
                ..Pad::default()
            }
            .unsafe_activity()
        );
    }
    #[test]
    fn every_required_export_is_mandatory() {
        unsafe extern "C" fn stub() {}
        let ptr = stub as *const () as usize;
        let mut names = Vec::new();
        assert!(
            resolve_with(|name| {
                names.push(name);
                ptr
            })
            .is_some()
        );
        assert_eq!(names.len(), 14);
        for missing in names {
            let result = resolve_with(|name| if name == missing { 0 } else { ptr });
            let menu_only = [
                b"keyboardHandlerRegister\0".as_slice(),
                b"blockGameInput\0",
                b"drawRect\0",
                b"drawText\0",
                b"showNotification\0",
            ]
            .contains(&missing);
            assert_eq!(result.is_some(), menu_only, "missing export {:?}", missing);
        }
    }
}

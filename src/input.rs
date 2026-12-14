//! Original per-frame control requests, from the script fiber only.
//! No camera/runner hooks or state writes. Unknown mouse backend: navigation stays available.
use crate::Api;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
static RUNNER_063: AtomicBool = AtomicBool::new(false);
pub fn runner_063() -> bool {
    RUNNER_063.load(Ordering::Acquire)
}
static CALLS: AtomicU64 = AtomicU64::new(0);
static RETURNS: AtomicU64 = AtomicU64::new(0);
pub fn counts() -> (u64, u64) {
    (
        CALLS.load(Ordering::Relaxed),
        RETURNS.load(Ordering::Relaxed),
    )
}
pub const DISABLE: u64 = 0xf863094301664992;
pub const ACTIONS: [u32; 6] = [
    0x07ce1e61, // input_attack
    0xf84fa74f, // input_aim
    0xf4330038, // input_veh_attack
    0xd7cafcef, // input_veh_aim
    0x27ad4433, // input_veh_passenger_attack
    0xee2804d0, // input_veh_passenger_aim
];
#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        out: *mut *mut c_void,
        name: *const u16,
        implementation: *const u16,
        flags: u32,
    ) -> i32;
    fn BCryptHash(
        algorithm: *mut c_void,
        secret: *const u8,
        secret_len: u32,
        input: *const u8,
        input_len: u32,
        output: *mut u8,
        output_len: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(algorithm: *mut c_void, flags: u32) -> i32;
}
fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    let len = u32::try_from(bytes.len()).ok()?;
    let mut handle = std::ptr::null_mut();
    let name: Vec<u16> = "SHA256".encode_utf16().chain(Some(0)).collect();
    if unsafe { BCryptOpenAlgorithmProvider(&mut handle, name.as_ptr(), std::ptr::null(), 0) } < 0 {
        return None;
    }
    let mut hash = [0; 32];
    let status = unsafe {
        BCryptHash(
            handle,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            len,
            hash.as_mut_ptr(),
            32,
        )
    };
    unsafe { BCryptCloseAlgorithmProvider(handle, 0) };
    if status < 0 { None } else { Some(hash) }
}
fn backend(hash: &str) -> Option<&'static str> {
    match hash {
        "de963401c671b865945313f6e2ec27b53efca6f6f5e51b63e091e5465159c471" => Some("VODKA 0.6.3"),
        "19043e468089703b21f64eff8963138685ce194f60ef6ed1f82b6b791fe1e037" => Some("VODKA 0.5.5"),
        _ => None,
    }
}
pub fn controls_ready(api: &Api) -> bool {
    if unsafe { (api.native_exists)(DISABLE) } == 0 {
        crate::log(
            "Control safeguards unavailable: native missing; public SDK navigation remains available",
        );
        return false;
    }
    let mut code = [0u8; 83];
    let base = crate::BASE.load(std::sync::atomic::Ordering::Acquire);
    if crate::read_bytes(base + 0x4bc94f0, &mut code).is_none()
        || code.iter().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        }) != 0xe263834aa7609aaa
    {
        crate::log(
            "Control safeguards unavailable: original control-native code mismatch/conflict",
        );
        return false;
    }
    true
}
pub fn supported(api: &Api) -> bool {
    if unsafe { (api.native_exists)(DISABLE) } == 0 {
        crate::log("Mouse capture unavailable: DISABLE_CONTROL_ACTION is missing");
        return false;
    }
    let name = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| sha256(&b))
        .map(|h| h.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let Some(name) = name else {
        crate::log("Mouse capture unavailable: runner fingerprint could not be read");
        return false;
    };
    let Some(version) = backend(&name) else {
        crate::log(&format!(
            "Mouse capture unavailable: unverified input backend SHA-256={name}; keyboard/controller menu and HUD remain available"
        ));
        return false;
    };
    RUNNER_063.store(
        name == "de963401c671b865945313f6e2ec27b53efca6f6f5e51b63e091e5465159c471",
        Ordering::Release,
    );
    crate::log(&format!(
        "Input backend {version}, SHA-256={name}; Attack/Aim safeguards only; camera capture requires verified raw-source hook"
    ));
    true
}
pub fn suppress(api: &Api) {
    // Native p0=0, p1=action Hash, p2=true (three zero-extended VM cells).
    // Reissue only while open/closing drain. Never ENABLE: it could undo a
    // different script's suppression. Original requests expire with their frame.
    // Beta.2's two Look requests were ineffective. Camera isolation is now
    // exclusively at the runner's raw source; keep only the existing safeguards.
    let debug = crate::menu::DEBUG.load(Ordering::Relaxed);
    for action in &ACTIONS {
        if debug {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe {
            (api.native_init)(DISABLE);
            (api.native_push)(0);
            (api.native_push)(u64::from(*action));
            (api.native_push)(1);
            (api.native_call)();
        }
        if debug {
            RETURNS.fetch_add(1, Ordering::Relaxed);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crypto_and_backend_identity() {
        assert_eq!(
            sha256(b"abc")
                .unwrap()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(backend("unknown"), None);
        assert_eq!(
            backend("de963401c671b865945313f6e2ec27b53efca6f6f5e51b63e091e5465159c471"),
            Some("VODKA 0.6.3")
        );
    }
}

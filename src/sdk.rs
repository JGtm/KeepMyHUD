//! ViceHook script-time capability checks and diagnostic version classification.
//! Export availability and runtime validation determine initialization.

use crate::{Api, log};
use std::ffi::CStr;

pub(super) type Feature = unsafe extern "C" fn(*const i8) -> i32;
pub(super) type Build = unsafe extern "C" fn(*mut i8, i32) -> i32;

fn build_text(build: Build) -> Option<String> {
    let mut bytes = [0u8; 128];
    let len = unsafe { build(bytes.as_mut_ptr().cast(), bytes.len() as i32) };
    // Both SDKs return the full length, even when the buffer was truncated.
    let text = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
    (len > 0 && len as usize == text.len() && !text.chars().any(char::is_control))
        .then(|| text.to_owned())
}

// SDK 0.34 main.h: query on the script fiber after startup. VISE's
// probe_hook_feature also reports 0 for bridge stubs. Never infer that
// a positive result validates runtime data or native IDs.
fn checked(raw: &Api, query: impl Fn(&CStr) -> i32, yield_frame: impl Fn()) -> Option<Api> {
    for attempt in 0..=3 {
        let mut api = *raw;
        let mut retry = false;
        let mut denied = Vec::new();
        let mut available = |name: &CStr| {
            let code = query(name);
            if code == 1 {
                return true;
            }
            retry |= code == 0;
            denied.push(format!("{}={code}", name.to_string_lossy()));
            false
        };
        // scriptRegister has already delivered this callback. Never yield
        // via a denied scriptWait, even for a transient failure.
        if !available(c"scriptWait") {
            log(&format!("SDK inactive: {}", denied[0]));
            return None;
        }
        let mut core = true;
        for name in [
            c"getGameBase",
            c"getGameVersion",
            c"nativeExists",
            c"nativeInit",
            c"nativePush64",
            c"nativeCall",
        ] {
            core &= available(name);
        }
        macro_rules! check {
            ($field:ident,$name:expr) => {
                if api.$field.is_some() && !available($name) {
                    api.$field = None;
                }
            };
        }
        check!(owner_push, c"inputOwnerPush");
        check!(owner_pop, c"inputOwnerPop");
        check!(owner_is_top, c"inputOwnerIsTop");
        check!(owner_top, c"inputOwnerTop");
        check!(keyboard, c"keyboardHandlerRegister");
        check!(block_input, c"blockGameInput");
        check!(draw_rect, c"drawRect");
        check!(draw_text, c"drawText");
        check!(text_width, c"getTextWidth");
        check!(notification, c"showNotification");
        check!(get_pad, c"getPadState");
        check!(block_key, c"blockGameKey");
        check!(game_in_view, c"gameInView");
        check!(hook_key, c"getHookKey");
        check!(build, c"getHookBuild");
        check!(hook_version, c"getHookVersion");
        if retry && attempt < 3 {
            yield_frame();
            continue;
        }
        if !denied.is_empty() {
            log(&format!(
                "SDK features denied (core={core}): {}",
                denied.join(", ")
            ));
        }
        return core.then_some(api);
    }
    None
}

fn version_label(version: Option<u32>) -> String {
    version.map_or_else(|| "unknown".into(), |v| format!("0x{v:06x}"))
}

pub(super) fn prepare(raw: &Api) -> Option<Api> {
    let (api, mode) = match raw.feature {
        Some(query) => (
            checked(
                raw,
                |name| unsafe { query(name.as_ptr()) },
                || unsafe { (raw.wait)(0) },
            )?,
            "getHookFeature",
        ),
        None => (*raw, "exports only"),
    };
    let version = version_label(api.hook_version.map(|get| unsafe { get() }));
    let build = api
        .build
        .and_then(build_text)
        .unwrap_or_else(|| "unknown".into());
    log(&format!(
        "ViceHook SDK {version}, build={build}, checks={mode}"
    ));
    Some(api)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_reported_without_a_warning() {
        for version in [0x302, 0x601, 0x900, 0x901] {
            assert_eq!(version_label(Some(version)), format!("0x{version:06x}"));
        }
    }

    #[test]
    fn unknown_versions_are_diagnostic_only() {
        for version in [
            0,
            0x301,
            0x700,
            0x902,
            0x9ff,
            0xa00,
            0x1e00,
            0x2000,
            0x2200,
            0x10000,
            u32::MAX,
        ] {
            assert_eq!(version_label(Some(version)), format!("0x{version:06x}"));
        }
    }

    fn exports() -> Api {
        unsafe extern "C" fn unused() {}
        crate::resolve_with(|_| unused as *const () as usize).unwrap()
    }

    #[test]
    fn legacy_exports_without_probe_or_build_accept_future_versions() {
        assert_eq!(version_label(None), "unknown");
        unsafe extern "C" fn future() -> u32 {
            0x020100
        }
        let mut raw = exports();
        raw.feature = None;
        raw.build = None;
        raw.hook_version = Some(future);
        assert!(prepare(&raw).unwrap().menu_capabilities(false).menu());
        raw.hook_version = None;
        assert!(prepare(&raw).is_some());
    }

    #[test]
    fn bridge_stubs_and_unknown_results_are_not_callable() {
        let frames = std::cell::Cell::new(0);
        let mut raw = exports();
        raw.block_key = None;
        let api = checked(
            &raw,
            |n| match n.to_bytes() {
                b"getPadState" | b"inputOwnerPop" | b"getTextWidth" => 0,
                b"showNotification" => -1,
                b"getHookKey" => 2,
                b"blockGameKey" => panic!("missing export queried"),
                _ => 1,
            },
            || frames.set(frames.get() + 1),
        )
        .unwrap();
        assert_eq!(frames.get(), 3);
        assert!(
            api.text_width.is_none()
                && api.owner_pop.is_none()
                && api.get_pad.is_none()
                && api.notification.is_none()
                && api.hook_key.is_none()
                && api.block_key.is_none()
        );
        let caps = api.menu_capabilities(false);
        assert!(caps.menu() && !caps.controller);
    }

    #[test]
    fn late_features_recover_from_original_exports() {
        let frames = std::cell::Cell::new(0);
        let api = checked(
            &exports(),
            |n| {
                if frames.get() == 0 && (n == c"drawText" || n == c"getGameBase") {
                    0
                } else {
                    1
                }
            },
            || frames.set(frames.get() + 1),
        )
        .unwrap();
        assert_eq!(frames.get(), 1);
        assert!(api.draw_text.is_some());
    }

    #[test]
    fn denied_core_stops_initialization_and_denied_wait_never_yields() {
        assert!(checked(&exports(), |n| i32::from(n != c"scriptWait"), || panic!()).is_none());
        assert!(checked(&exports(), |n| i32::from(n != c"nativeCall"), || {}).is_none());
        let api = checked(&exports(), |n| i32::from(n != c"drawRect"), || {}).unwrap();
        let caps = api.menu_capabilities(false);
        assert!(caps.hud && !caps.menu());
    }

    #[test]
    fn build_string_is_bounded_and_single_line() {
        unsafe extern "C" fn valid(out: *mut i8, _: i32) -> i32 {
            unsafe {
                std::ptr::copy_nonoverlapping(c"dev".as_ptr(), out, 4);
            }
            3
        }
        unsafe extern "C" fn truncated(_: *mut i8, _: i32) -> i32 {
            200
        }
        unsafe extern "C" fn multiline(out: *mut i8, _: i32) -> i32 {
            unsafe { *out = 10 };
            1
        }
        assert_eq!(build_text(valid).as_deref(), Some("dev"));
        assert!(build_text(truncated).is_none());
        assert!(build_text(multiline).is_none());
    }
}

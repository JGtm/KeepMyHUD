//! Stock single-line SDK toasts; wait for its actual window, not gameplay.
use crate::{Api, config::Config};
use std::ffi::{CString, c_void};
#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(C)]
#[derive(Default)]
struct Size {
    cx: i32,
    cy: i32,
}
#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowExW(
        parent: *mut c_void,
        after: *mut c_void,
        class: *const u16,
        title: *const u16,
    ) -> *mut c_void;
    fn GetWindowThreadProcessId(h: *mut c_void, pid: *mut u32) -> u32;
    fn GetWindow(h: *mut c_void, command: u32) -> *mut c_void;
    fn GetClientRect(h: *mut c_void, r: *mut Rect) -> i32;
    fn IsIconic(h: *mut c_void) -> i32;
    fn GetDC(h: *mut c_void) -> *mut c_void;
    fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escape: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SelectObject(dc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    fn GetTextExtentPoint32W(dc: *mut c_void, text: *const u16, len: i32, size: *mut Size) -> i32;
}
#[derive(Default)]
pub struct Ready {
    sent: bool,
    next: u64,
}
fn compact(label: String) -> String {
    label
        .replace("Ctrl+", "C+")
        .replace("Shift+", "S+")
        .replace("Alt+", "A+")
        .replace("PageDown", "PgDn")
        .replace("PageUp", "PgUp")
        .replace("Space", "Spc")
}
fn lines(config: &Config, fits: impl Fn(&str) -> bool) -> Option<[String; 2]> {
    let first = "KeepMyHUD 1.0.1 ready".to_string();
    if !fits(&first) {
        return None;
    }
    let m = config.menu.label();
    let t = config.toggle.label();
    [
        format!("{m}: Settings | {t}: Toggle HUD"),
        format!("Menu {} | HUD {}", compact(m.clone()), compact(t.clone())),
        format!(
            "M:{} H:{}",
            compact(m).replace('+', ""),
            compact(t).replace('+', "")
        ),
    ]
    .into_iter()
    .find(|line| fits(line))
    .map(|second| [first, second])
}
impl Ready {
    pub fn tick(&mut self, api: &Api, config: &Config) {
        let Some(notify) = api.notification else {
            return;
        };
        if self.sent || crate::now() < self.next {
            return;
        }
        self.next = crate::now() + 100;
        let class: Vec<u16> = "ViceHookOverlay".encode_utf16().chain(Some(0)).collect();
        let mut after = std::ptr::null_mut();
        let mut owner = std::ptr::null_mut();
        loop {
            let h = unsafe {
                FindWindowExW(
                    std::ptr::null_mut(),
                    after,
                    class.as_ptr(),
                    std::ptr::null(),
                )
            };
            if h.is_null() {
                break;
            }
            after = h;
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, &mut pid) };
            if pid == unsafe { GetCurrentProcessId() } {
                owner = unsafe { GetWindow(h, 4) };
                break;
            }
        }
        if owner.is_null()
            || crate::window::foreground() != Some(owner as usize)
            || unsafe { IsIconic(owner) } != 0
        {
            return;
        }
        let mut r = Rect::default();
        if unsafe { GetClientRect(owner, &mut r) } == 0 || r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let dc = unsafe { GetDC(owner) };
        if dc.is_null() {
            return;
        }
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(Some(0)).collect();
        let pixels = (r.bottom as f32 * 0.019 + 0.5) as i32;
        let font = unsafe {
            CreateFontW(
                -pixels.max(6),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                face.as_ptr(),
            )
        };
        if font.is_null() {
            unsafe { ReleaseDC(owner, dc) };
            return;
        }
        let old = unsafe { SelectObject(dc, font) };
        if old.is_null() || old as isize == -1 {
            unsafe {
                DeleteObject(font);
                ReleaseDC(owner, dc)
            };
            return;
        }
        // SDK panel is 0.30w with left padding 0.011w. Extra safety margin allows
        // for small DirectWrite/GDI metric differences; never send an overlong line.
        let text = lines(config, |s| {
            let wide: Vec<u16> = s.encode_utf16().collect();
            let mut size = Size::default();
            (unsafe { GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size) }) != 0
                && size.cx as f32 <= r.right as f32 * 0.26
        });
        unsafe {
            SelectObject(dc, old);
            DeleteObject(font);
            ReleaseDC(owner, dc)
        };
        if let Some(lines) = text {
            self.sent = true;
            // Newer notifications are lower: version first, bindings second.
            for text in lines {
                if let Ok(text) = CString::new(text) {
                    unsafe { notify(text.as_ptr()) }
                }
            }
            crate::debug_log!(
                "Two single-line ready notifications queued once; ViceHook overlay owner available (loading permitted)"
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_lines_and_compact_live_bindings() {
        let c = Config {
            startup: false,
            ..Config::default()
        };
        let text = lines(&c, |_| true).unwrap();
        assert_eq!(text[0], "KeepMyHUD 1.0.1 ready");
        assert_eq!(text[1], "Ctrl+F7: Settings | Ctrl+F8: Toggle HUD");
        assert!(text.iter().all(|s| !s.contains('\n')));
        let c = Config {
            menu: crate::hotkey::Chord::parse("Ctrl+Shift+Alt+PageDown").unwrap(),
            toggle: crate::hotkey::Chord::parse("Ctrl+Shift+Alt+F24").unwrap(),
            ..c
        };
        let compact = lines(&c, |s| s.len() <= 36).unwrap();
        assert!(compact[1].contains("PgDn") && compact[1].contains("F24"));
        assert!(lines(&c, |_| false).is_none());
    }
}

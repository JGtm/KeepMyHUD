//! Single-line startup notifications for both windowed and in-frame overlays.
use crate::{Api, config::Config, hotkey::Chord};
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
    fn IsWindowVisible(h: *mut c_void) -> i32;
    fn GetClientRect(h: *mut c_void, r: *mut Rect) -> i32;
    fn IsIconic(h: *mut c_void) -> i32;
    fn GetDC(h: *mut c_void) -> *mut c_void;
    fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32;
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
    candidate: Option<(usize, u64)>,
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

#[derive(Clone, Copy)]
enum Hints {
    Both,
    Toggle,
    None,
}
fn lines(config: &Config, hints: Hints, fits: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let first = format!("KeepMyHUD {} ready", env!("CARGO_PKG_VERSION"));
    let first = [first, "KeepMyHUD ready".into()]
        .into_iter()
        .find(|line| fits(line))?;
    let mut result = vec![first];
    let m = config.menu.label();
    let t = config.toggle.label();
    let menu = matches!(hints, Hints::Both) && config.menu != Chord::NONE;
    let toggle = !matches!(hints, Hints::None) && config.toggle != Chord::NONE;
    let choices = match (menu, toggle) {
        (true, true) => vec![
            format!("{m}: Settings | {t}: Toggle HUD"),
            format!("Menu {} | HUD {}", compact(m.clone()), compact(t.clone())),
            format!(
                "M:{} H:{}",
                compact(m).replace('+', ""),
                compact(t).replace('+', "")
            ),
        ],
        (true, false) => vec![format!("{m}: Settings"), format!("Menu {}", compact(m))],
        (false, true) => vec![format!("{t}: Toggle HUD"), format!("HUD {}", compact(t))],
        (false, false) => vec![],
    };
    if let Some(second) = choices.into_iter().find(|line| fits(line)) {
        result.push(second);
    }
    Some(result)
}

fn gdi_lines(owner: *mut c_void, r: &Rect, config: &Config, hints: Hints) -> Option<Vec<String>> {
    let dc = unsafe { GetDC(owner) };
    if dc.is_null() {
        return None;
    }
    let face: Vec<u16> = "Segoe UI".encode_utf16().chain(Some(0)).collect();
    let pixels = (r.bottom as f32 * FONT_SIZE + 0.5) as i32;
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
        return None;
    }
    let old = unsafe { SelectObject(dc, font) };
    if old.is_null() || old as isize == -1 {
        unsafe {
            DeleteObject(font);
            ReleaseDC(owner, dc)
        };
        return None;
    }
    // SDK panel is 0.30w with left padding 0.011w. Extra safety margin allows
    // for small DirectWrite/GDI metric differences; never send an overlong line.
    let text = lines(config, hints, |s| {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut size = Size::default();
        (unsafe { GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size) }) != 0
            && size.cx as f32 <= r.right as f32 * MAX_WIDTH
    });
    unsafe {
        SelectObject(dc, old);
        DeleteObject(font);
        ReleaseDC(owner, dc)
    };

    text
}

const FONT_SIZE: f32 = 0.019;
const MAX_WIDTH: f32 = 0.26;
fn sdk_lines(
    config: &Config,
    hints: Hints,
    measure: unsafe extern "C" fn(*const i8, f32) -> f32,
) -> Option<Vec<String>> {
    lines(config, hints, |s| {
        let Ok(line) = CString::new(s) else {
            return false;
        };
        let width = unsafe { measure(line.as_ptr(), FONT_SIZE) };
        width > 0.0 && width <= MAX_WIDTH
    })
}
impl Ready {
    // Wait for the same foreground window to settle, even during loading.
    fn eligible(&mut self, fg: Option<usize>, now: u64) -> Option<u64> {
        if self.sent {
            return None;
        }
        let Some(hwnd) = fg else {
            self.candidate = None;
            return None;
        };
        let since = match self.candidate {
            Some((last, since)) if last == hwnd => since,
            _ => {
                self.candidate = Some((hwnd, now));
                return None;
            }
        };
        let age = now.saturating_sub(since);
        if age < 500 || now < self.next {
            return None;
        }
        self.next = now.saturating_add(100);
        Some(age)
    }
    fn send(&mut self, messages: Vec<String>, notify: unsafe extern "C" fn(*const i8)) {
        if self.sent {
            return;
        }
        self.sent = true;
        for message in messages {
            if let Ok(text) = CString::new(message) {
                unsafe { notify(text.as_ptr()) };
            }
        }
    }
    pub fn tick(
        &mut self,
        api: &Api,
        config: &Config,
        fg: Option<usize>,
        now: u64,
        settings: bool,
    ) {
        let Some(notify) = api.notification else {
            return;
        };
        let Some(age) = self.eligible(fg, now) else {
            return;
        };
        let Some(hwnd) = fg else {
            return;
        };
        let owner = hwnd as *mut c_void;
        let mut r = Rect::default();
        if unsafe {
            IsIconic(owner) != 0 || IsWindowVisible(owner) == 0 || GetClientRect(owner, &mut r) == 0
        } || r.right <= 0
            || r.bottom <= 0
        {
            self.candidate = None;
            return;
        }
        let hints = if api.keyboard.is_none() {
            Hints::None
        } else if settings {
            Hints::Both
        } else {
            Hints::Toggle
        };
        let sdk = api
            .text_width
            .and_then(|measure| sdk_lines(config, hints, measure));
        // Some SDKs report zero until the viewport exists. Give them time
        // before falling back to the same GDI estimate as legacy builds.
        if sdk.is_none() && api.text_width.is_some() && age < 2000 {
            return;
        }
        let source = if sdk.is_some() { "getTextWidth" } else { "GDI" };
        let Some(messages) = sdk.or_else(|| gdi_lines(owner, &r, config, hints)) else {
            self.next = now.saturating_add(1000);
            return;
        };
        if crate::window::foreground() != fg {
            self.candidate = None;
            return;
        }
        crate::debug_log!(
            "Ready notification request: lines={} width={source}",
            messages.len()
        );
        self.send(messages, notify);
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
        let text = lines(&c, Hints::Both, |_| true).unwrap();
        assert_eq!(
            text[0],
            concat!("KeepMyHUD ", env!("CARGO_PKG_VERSION"), " ready")
        );
        assert_eq!(text[1], "Ctrl+F7: Settings | Ctrl+F8: Toggle HUD");
        assert!(text.iter().all(|s| !s.contains('\n')));
        let c = Config {
            menu: crate::hotkey::Chord::parse("Ctrl+Shift+Alt+PageDown").unwrap(),
            toggle: crate::hotkey::Chord::parse("Ctrl+Shift+Alt+F24").unwrap(),
            ..c
        };
        let compact = lines(&c, Hints::Both, |s| s.len() <= 36).unwrap();
        assert!(compact[1].contains("PgDn") && compact[1].contains("F24"));
        assert!(lines(&c, Hints::Both, |_| false).is_none());
    }

    #[test]
    fn foreground_must_be_stable_and_notifications_are_sent_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn notify(_: *const i8) {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
        let mut r = Ready::default();
        assert_eq!(r.eligible(Some(1), 0), None);
        assert_eq!(r.eligible(None, 501), None);
        assert_eq!(r.eligible(Some(1), 502), None);
        assert_eq!(r.eligible(Some(2), 1002), None);
        assert_eq!(r.eligible(Some(2), 1502), Some(500));
        assert_eq!(r.eligible(Some(2), 1503), None);
        for _ in 0..2 {
            r.send(
                lines(&Config::default(), Hints::Both, |_| true).unwrap(),
                notify,
            );
        }
        assert_eq!(COUNT.load(Ordering::Relaxed), 2);
        assert_eq!(r.eligible(Some(2), 5000), None);
    }
    #[test]
    fn only_advertise_available_bindings() {
        let c = Config::default();
        let t = lines(&c, Hints::Toggle, |_| true).unwrap();
        assert_eq!(t[1], "Ctrl+F8: Toggle HUD");
        assert_eq!(lines(&c, Hints::None, |_| true).unwrap().len(), 1);
        assert_eq!(
            lines(&c, Hints::Both, |s| s.len() <= 15).unwrap()[0],
            "KeepMyHUD ready"
        );
        let no_menu = Config {
            menu: Chord::NONE,
            ..Config::default()
        };
        let t = lines(&no_menu, Hints::Both, |_| true).unwrap();
        assert_eq!(t[1], "Ctrl+F8: Toggle HUD");
        let no_toggle = Config {
            toggle: Chord::NONE,
            ..Config::default()
        };
        let t = lines(&no_toggle, Hints::Both, |_| true).unwrap();
        assert_eq!(t[1], "Ctrl+F7: Settings");
        assert_eq!(lines(&no_toggle, Hints::Toggle, |_| true).unwrap().len(), 1);
    }
    #[test]
    fn sdk_measurement_rejects_missing_or_invalid_width() {
        unsafe extern "C" fn zero(_: *const i8, _: f32) -> f32 {
            0.0
        }
        unsafe extern "C" fn bad(_: *const i8, _: f32) -> f32 {
            f32::NAN
        }
        unsafe extern "C" fn ok(_: *const i8, _: f32) -> f32 {
            0.2
        }
        let c = Config::default();
        assert!(sdk_lines(&c, Hints::Both, zero).is_none());
        assert!(sdk_lines(&c, Hints::Both, bad).is_none());
        assert_eq!(sdk_lines(&c, Hints::Both, ok).unwrap().len(), 2);
    }
}

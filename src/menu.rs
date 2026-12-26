use crate::{
    Api, FEATURE,
    capabilities::Capabilities,
    config::{self, Config},
    hotkey::{Chord, Keys},
    input,
    navigation::{self, Action, Navigation},
    window,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    Menu,
    Toggle,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Closed,
    Acquiring,
    Open,
    Draining,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseReason {
    CloseButton,
    Escape,
    MenuHotkey,
    ControllerInput,
    FocusLost,
    GameplayContextLost,
    CaptureExpired,
    #[cfg(test)]
    CaptureRejected,
    WindowChanged,
    WindowInterrupted,
    OverlayUnavailable,
}
impl CloseReason {
    fn drains(self) -> bool {
        matches!(
            self,
            Self::CloseButton | Self::Escape | Self::MenuHotkey | Self::ControllerInput
        )
    }
}
#[derive(Default)]
struct Lifecycle {
    phase: Phase,
    #[cfg(test)]
    last_close: Option<CloseReason>,
    save_ms: u64,
    saved_at: u64,
    click_at: u64,
    tick_gap: u64,
}
struct State {
    config: Config,
    enabled: bool,
    open: bool,
    capture: Option<Binding>,
    keys: Keys,
    dirty: bool,
    path: PathBuf,
    message: String,
    cursor: [f32; 2],
    drain: u64,
    last_tick: u64,
    check_at: u64,
    file_state: Option<(std::time::SystemTime, u64)>,
    gate_at: u64,
    gate_allowed: bool,
    gate_reason: &'static str,
    lifecycle: Lifecycle,
    caps: Capabilities,
    mouse: bool,
    navigation: Navigation,
    ready: crate::notification::Ready,
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static AVAILABLE: AtomicBool = AtomicBool::new(false);
pub static DEBUG: AtomicBool = AtomicBool::new(false);
pub fn publish(enabled: bool, mask: u8) {
    let desired = (u64::from(!mask & 31) << 1) | u64::from(enabled);
    let _ = FEATURE.try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
        (old & 63 != desired).then(|| ((old & !63).wrapping_add(64)) | desired)
    });
}
pub fn init(path: PathBuf) {
    let (config, warnings) = config::load(&path);
    for w in warnings {
        crate::log(&w)
    }
    crate::log(&format!(
        "Configuration loaded: startup={} mask={:05b} menu={} toggle={} debug={}",
        config.startup,
        config.mask,
        config.menu.label(),
        config.toggle.label(),
        config.debug
    ));
    publish(config.startup, config.mask);
    DEBUG.store(config.debug, Ordering::Relaxed);
    let _ = STATE.set(Mutex::new(State {
        enabled: config.startup,
        config,
        open: false,
        capture: None,
        keys: Keys::default(),
        dirty: false,
        path,
        message: String::new(),
        cursor: [0.5, 0.5],
        drain: 0,
        last_tick: crate::now(),
        check_at: 0,
        file_state: None,
        gate_at: 0,
        gate_allowed: false,
        gate_reason: "waiting for gameplay gate",
        lifecycle: Lifecycle::default(),
        caps: Capabilities::default(),
        mouse: false,
        navigation: Navigation::default(),
        ready: crate::notification::Ready::default(),
    }));
}
pub fn set_capabilities(caps: Capabilities) {
    if let Some(state) = STATE.get()
        && let Ok(mut s) = state.lock()
    {
        s.caps = caps;
        if !caps.render {
            s.gate_reason = "menu rendering APIs unavailable";
        } else if !caps.menu() {
            s.gate_reason = "navigation input APIs unavailable";
        }
    }
}
fn phase(s: &mut State, next: Phase) {
    if s.lifecycle.phase != next {
        crate::debug_log!("Settings capture: {:?} -> {next:?}", s.lifecycle.phase);
        s.lifecycle.phase = next;
    }
}
fn open(s: &mut State) {
    s.open = true;
    s.drain = 0;
    s.mouse = s.caps.mouse;
    s.navigation.begin();
    s.message = if s.mouse {
        String::new()
    } else {
        if s.caps.controller {
            "Keyboard/controller mode; mouse unavailable"
        } else {
            "Keyboard mode; mouse unavailable"
        }
        .into()
    };
    window::discard_pending();
    phase(s, Phase::Acquiring);
    crate::debug_log!("Settings opened");
}
fn close(s: &mut State, reason: CloseReason, detail: &str) {
    if s.open {
        let now = crate::now();
        s.open = false;
        s.capture = None;
        s.navigation.clear_actions();
        if !reason.drains() {
            s.navigation.clear();
        }
        s.drain = if reason.drains() { now + 200 } else { 0 };
        #[cfg(test)]
        {
            s.lifecycle.last_close = Some(reason);
        }
        if crate::menu::DEBUG.load(Ordering::Relaxed) {
            let evidence = window::evidence();
            crate::log(&format!(
                "Settings closed: reason={reason:?}; {detail}; phase={:?} tick_gap_ms={} since_tick_ms={} last_save_ms={} since_save_ms={:?} since_click_ms={:?}; {}",
                s.lifecycle.phase,
                s.lifecycle.tick_gap,
                now.saturating_sub(s.last_tick),
                s.lifecycle.save_ms,
                (s.lifecycle.saved_at != 0).then(|| now.saturating_sub(s.lifecycle.saved_at)),
                (s.lifecycle.click_at != 0).then(|| now.saturating_sub(s.lifecycle.click_at)),
                evidence
            ));
        } else if !matches!(
            reason,
            CloseReason::CloseButton | CloseReason::Escape | CloseReason::MenuHotkey
        ) {
            crate::log(&format!("Settings closed: reason={reason:?}; {detail}"));
        }
        window::discard_pending();
        phase(
            s,
            if reason.drains() {
                Phase::Draining
            } else {
                Phase::Closed
            },
        );
    } else if !reason.drains() {
        s.navigation.clear();
        s.drain = 0;
        phase(s, Phase::Closed);
    }
}
fn persist(s: &mut State) {
    if !s.dirty {
        return;
    }
    s.dirty = false;
    let start = DEBUG.load(Ordering::Relaxed).then(crate::now);
    let result = config::save(&s.path, &s.config);
    if let Some(start) = start {
        s.lifecycle.saved_at = crate::now();
        s.lifecycle.save_ms = s.lifecycle.saved_at.saturating_sub(start);
    }
    match result {
        Ok(()) => {
            s.file_state = config::file_state(&s.path);
            s.message = "Settings saved".into();
            crate::debug_log!(
                "Configuration saved: startup={} mask={:05b} menu={} toggle={} debug={} save_ms={}",
                s.config.startup,
                s.config.mask,
                s.config.menu.label(),
                s.config.toggle.label(),
                s.config.debug,
                s.lifecycle.save_ms
            );
        }
        Err(e) => {
            s.message = format!("Save failed: {e}. Changes are live; check INI permissions.");
            crate::log(&s.message)
        }
    }
}
fn enabled(s: &mut State, v: bool) {
    s.enabled = v;
    publish(s.enabled, s.config.mask);
    crate::log(if v { "HUD ON" } else { "HUD OFF" });
}
fn apply_external(s: &mut State, new: Config) {
    if new != s.config {
        s.config = new;
        s.capture = None;
        publish(s.enabled, s.config.mask);
        DEBUG.store(s.config.debug, Ordering::Relaxed);
        s.message = "INI changes applied".into();
        crate::debug_log!(
            "External INI applied: startup={} mask={:05b} menu={} toggle={} debug={}; temporary ON/OFF retained",
            s.config.startup,
            s.config.mask,
            s.config.menu.label(),
            s.config.toggle.label(),
            s.config.debug
        );
    }
}
fn key(s: &mut State, chord: Chord) {
    if chord.key == 0x1b {
        if s.capture.take().is_some() {
            s.message = "Key capture cancelled".into()
        } else {
            close(s, CloseReason::Escape, "keyboard Escape")
        }
        return;
    }
    if let Some(binding) = s.capture {
        let other = if binding == Binding::Menu {
            s.config.toggle
        } else {
            s.config.menu
        };
        let result = chord.validate().and_then(|_| {
            if chord == other {
                Err("Menu and toggle bindings must differ".into())
            } else {
                Ok(())
            }
        });
        match result {
            Ok(()) => {
                let old = s.config.clone();
                if binding == Binding::Menu {
                    s.config.menu = chord
                } else {
                    s.config.toggle = chord
                }
                s.capture = None;
                s.dirty |= s.config != old;
                s.message = "Binding applied".into();
            }
            Err(e) => s.message = e,
        }
        return;
    }
    if chord == s.config.menu {
        if s.open {
            close(s, CloseReason::MenuHotkey, "configured menu chord")
        } else if AVAILABLE.load(Ordering::Acquire) {
            open(s);
        } else {
            crate::log(&format!("Settings not opened: {}", s.gate_reason));
        }
        return;
    }
    if s.open
        && s.caps.keyboard
        && let Some(action) = navigation::keyboard(chord.key)
    {
        s.navigation.push(action);
        return;
    }
    if chord == s.config.toggle {
        enabled(s, !s.enabled)
    }
}
fn controller(s: &mut State, vk: u32, repeat: bool, up: bool) -> bool {
    if !(0xc3..=0xda).contains(&vk) {
        return false;
    }
    let edge = s.navigation.pad_edge(vk, repeat, up, s.open);
    if s.caps.controller && s.open && navigation::pad(vk).is_some() {
        if edge {
            s.navigation.push(navigation::pad(vk).unwrap());
        }
        return true;
    }
    if !up && !repeat {
        if s.open {
            close(
                s,
                CloseReason::ControllerInput,
                &format!("unsupported pad control vk=0x{vk:02x}"),
            );
        }
        s.keys.clear();
        window::capture(false);
    }
    true
}
fn interruption_reason(event: Option<&str>, gap: u64) -> Option<CloseReason> {
    if matches!(event, Some("WM_KILLFOCUS" | "WM_ACTIVATEAPP inactive")) {
        Some(CloseReason::FocusLost)
    } else if event.is_some() {
        Some(CloseReason::WindowInterrupted)
    } else if gap > 250 {
        Some(CloseReason::CaptureExpired)
    } else {
        None
    }
}
pub fn keyboard(vk: u32, repeat: bool, up: bool) {
    let Some(state) = STATE.get() else { return };
    let Ok(mut s) = state.lock() else { return };
    if window::foreground().is_none() {
        s.keys.clear();
        close(
            &mut s,
            CloseReason::FocusLost,
            "keyboard callback: no same-process foreground window",
        );
        return;
    }
    if controller(&mut s, vk, repeat, up) {
        return;
    }
    let open = s.open;
    s.navigation.key_state(vk, up, open);
    if let Some(chord) = s.keys.event(vk, repeat, up) {
        key(&mut s, chord)
    }
}
const NATIVES: [u64; 3] = [0x6F9A64F38E2B40A7, 0x20D007B80AB8D37F, 0xB7CB1BED799F158E];
pub fn ready(api: &Api) -> bool {
    NATIVES
        .into_iter()
        .all(|id| unsafe { (api.native_exists)(id) } != 0)
}
fn boolean(api: &Api, id: u64) -> Option<bool> {
    unsafe {
        (api.native_init)(id);
        let result = (api.native_call)();
        if result.is_null() {
            None
        } else {
            Some(*result != 0)
        }
    }
}
fn gameplay(api: &Api) -> Result<(), &'static str> {
    // Corroborated zero-argument bool wrappers, checked in the local executable.
    if boolean(api, NATIVES[0]) != Some(false) {
        return Err("loading screen active or unreadable");
    }
    if boolean(api, NATIVES[1]) != Some(false) {
        return Err("screen faded out or unreadable");
    }
    if boolean(api, NATIVES[2]) != Some(true) {
        return Err("gameplay camera inactive or unreadable");
    }
    let base = crate::BASE.load(Ordering::Acquire);
    let manager = crate::read::<usize>(base + 0x78aeed0)
        .filter(|v| *v != 0)
        .ok_or("UI manager unavailable")?;
    for slot in [0usize, 3] {
        let node = crate::read::<usize>(manager + 0x20 + slot * 8)
            .filter(|v| *v != 0)
            .ok_or("HUD parent unavailable")?;
        if crate::read::<u32>(node + 0xc) != Some(slot as u32) {
            return Err("HUD parent identity changed");
        }
        let value = crate::read::<u32>(node).ok_or("HUD parent state unreadable")?;
        if value & 0xa != 0 {
            return Err("HUD root or money parent suppressed");
        }
    }
    let status = crate::read::<usize>(manager + 0x20 + 59 * 8)
        .filter(|v| *v != 0)
        .ok_or("status parent unavailable")?;
    if crate::read::<u32>(status + 0xc) != Some(59) {
        return Err("status parent identity changed");
    }
    let own = crate::read::<u32>(status + 4).ok_or("status parent state unreadable")?;
    if own == 2 {
        return Err("status parent hard-hidden");
    }
    Ok(())
}

pub fn tick(api: &Api, overlay_ready: bool) {
    let Some(state) = STATE.get() else { return };
    let Ok(mut s) = state.lock() else { return };
    let State { ready, config, .. } = &mut *s;
    ready.tick(api, config);
    let tick = crate::now();
    s.lifecycle.tick_gap = tick.saturating_sub(s.last_tick);
    let interrupted = window::interrupted();
    if let Some(reason) = interruption_reason(interrupted, s.lifecycle.tick_gap) {
        let detail = if s.open {
            format!(
                "window_event={:?} callback_gap_ms={} limit_ms=250",
                interrupted, s.lifecycle.tick_gap
            )
        } else {
            String::new()
        };
        close(&mut s, reason, &detail);
        s.keys.clear();
    }
    s.last_tick = tick;
    if (s.open || tick >= s.check_at)
        && let Some(get) = api.hook_key
    {
        window::set_reserved(unsafe { get(0) }, unsafe { get(1) });
    }
    if tick >= s.check_at {
        s.check_at = tick + 1000;
        let current = config::file_state(&s.path);
        if s.file_state.is_some() && current != s.file_state && current.is_some() {
            if let Ok(text) = std::fs::read_to_string(&s.path) {
                let (new, warnings) = Config::parse(&text);
                for w in warnings {
                    crate::log(&w)
                }
                apply_external(&mut s, new);
            } else {
                crate::log("External INI could not be read; current configuration retained");
            }
        }
        if current.is_some() {
            s.file_state = current;
        }
    }
    let fg = window::foreground().filter(|_| api.game_in_view.is_none_or(|f| unsafe { f() != 0 }));
    if s.open && window::owner().is_some_and(|h| fg != Some(h)) {
        let reason = if fg.is_none() {
            CloseReason::FocusLost
        } else {
            CloseReason::WindowChanged
        };
        close(
            &mut s,
            reason,
            &format!("foreground={fg:?} owner={:?}", window::owner()),
        );
        window::capture(false);
        let _ = crate::runner::capture(false);
        persist(&mut s);
        return;
    }
    if fg.is_some() && (s.open || tick >= s.gate_at) {
        s.gate_at = tick + 100;
        match gameplay(api) {
            Ok(()) => s.gate_allowed = true,
            Err(reason) => {
                s.gate_allowed = false;
                s.gate_reason = reason;
            }
        }
    }
    let world_ready = fg.is_some() && s.gate_allowed;
    let available = overlay_ready && world_ready;
    AVAILABLE.store(available, Ordering::Release);
    if !available {
        let reason = if fg.is_none() {
            CloseReason::FocusLost
        } else if !overlay_ready {
            CloseReason::OverlayUnavailable
        } else {
            CloseReason::GameplayContextLost
        };
        let detail = if s.open {
            format!(
                "overlay_ready={overlay_ready} foreground={fg:?} gate_allowed={} gate={}",
                s.gate_allowed, s.gate_reason
            )
        } else {
            String::new()
        };
        close(&mut s, reason, &detail);
        s.drain = 0;
        phase(&mut s, Phase::Closed);
        s.keys.clear();
        window::capture(false);
        let _ = crate::runner::capture(false);
        persist(&mut s);
        return;
    }
    if s.open && (!window::healthy() && !fg.is_some_and(window::install)) {
        s.message = "Mouse focus unavailable; settings closed".into();
        crate::log(&s.message);
        close(
            &mut s,
            CloseReason::WindowChanged,
            "window procedure invalid/replaced or install rejected",
        );
    }
    if s.open && s.caps.controller {
        let mut pad = crate::Pad::default();
        if api.get_pad.is_some_and(|get| unsafe { get(&mut pad) != 0 }) && pad.unsafe_activity() {
            close(
                &mut s,
                CloseReason::ControllerInput,
                "stick/trigger/non-navigation pad input",
            );
        }
    }
    let block = s.open || crate::now() < s.drain;
    let mut draw_ready = s.open;
    if s.mouse && !s.open && block && window::healthy() {
        if !crate::runner::drain() {
            s.drain = 0;
        }
        window::discard_pending();
    } else if s.mouse && s.open && window::healthy() {
        match crate::runner::capture(true) {
            Ok(ready) => {
                draw_ready = ready;
                phase(&mut s, if ready { Phase::Open } else { Phase::Acquiring });
            }
            Err(reason) => {
                fallback_mouse(&mut s, reason);
                draw_ready = true;
            }
        }
    } else {
        let _ = crate::runner::capture(false);
    }
    let block = s.open || crate::now() < s.drain;
    if s.open && draw_ready {
        phase(&mut s, Phase::Open);
    }
    if !block {
        phase(&mut s, Phase::Closed);
    }
    let window_block = (block || s.navigation.held()) && window::healthy();
    if s.mouse && block {
        window::capture(window_block);
    } else {
        window::keyboard_capture(window_block);
    }
    if block {
        suppress_menu(api, s.caps.controls);
    }
    if s.open && draw_ready {
        process_navigation(&mut s);
        let (click, aspect) = if s.mouse {
            let old = s.cursor;
            let result = window::mouse(&mut s.cursor);
            if old != s.cursor || result.0 {
                s.navigation.pointer = true;
            }
            result
        } else {
            (false, window::aspect())
        };
        if click && DEBUG.load(Ordering::Relaxed) {
            s.lifecycle.click_at = crate::now();
        }
        if s.open {
            draw(api, &mut s, click, aspect);
        }
    }
    // ViceMenu's public per-key guard model: held navigation keys never spill
    // into the game when the menu closes. Older SDKs use the whole-keyboard flag.
    block_held(api, &s);
    persist(&mut s);
}
fn fallback_mouse(s: &mut State, reason: &str) {
    let mode = if s.caps.controller {
        "keyboard/controller"
    } else {
        "keyboard"
    };
    crate::log(&format!(
        "Mouse capture unavailable: {reason}; {mode} mode retained"
    ));
    let _ = crate::runner::capture(false);
    window::capture(false);
    s.mouse = false;
    s.navigation.pointer = false;
    s.message = format!("Mouse unavailable; use {mode}");
}

fn activate(s: &mut State, item: usize, confirm: bool) {
    let old = s.config.clone();
    match item {
        1 => enabled(s, !s.enabled),
        2 => s.config.startup = !s.config.startup,
        4..=8 => s.config.mask ^= 1 << [2, 3, 4, 1, 0][item - 4],
        10 if confirm => s.capture = Some(Binding::Menu),
        11 if confirm => s.capture = Some(Binding::Toggle),
        12 if confirm => {
            s.config = Config::default();
            s.capture = None;
            enabled(s, s.config.startup);
            s.message = "Defaults restored".into();
        }
        13 if confirm => close(s, CloseReason::CloseButton, "selected Close button"),
        _ => {}
    }
    if s.config != old {
        s.dirty = true;
        publish(s.enabled, s.config.mask);
        DEBUG.store(s.config.debug, Ordering::Relaxed);
    }
}
fn process_navigation(s: &mut State) {
    while s.open {
        let Some(action) = s.navigation.pop() else {
            break;
        };
        if action == Action::Back {
            key(s, Chord { mods: 0, key: 0x1b });
        } else if s.capture.is_none() {
            match action {
                Action::Up => s.navigation.move_selection(false),
                Action::Down => s.navigation.move_selection(true),
                Action::Left | Action::Right => activate(s, s.navigation.selected, false),
                Action::Confirm => activate(s, s.navigation.selected, true),
                Action::Back => {}
            }
        }
    }
}
fn suppress_menu(api: &Api, controls: bool) {
    if controls {
        input::suppress(api);
    }
    api.block(3);
}
fn block_held(api: &Api, s: &State) {
    let mut keys = s.navigation.held_keys().peekable();
    if keys.peek().is_some() {
        if let Some(block) = api.block_key {
            for key in keys {
                unsafe { block(key as i32) };
            }
        } else {
            api.block(1);
        }
    }
    if s.navigation.pad_held() {
        api.block(2);
    }
}
fn rect(api: &Api, x: f32, y: f32, w: f32, h: f32, color: u32) {
    if let Some(draw) = api.draw_rect {
        unsafe { draw(x, y, w, h, color) };
    }
}
fn text(api: &Api, value: &str, x: f32, y: f32, size: f32, color: u32, align: i32) {
    // Stock SDK copies text during the call, as with the previous temporary CString.
    let mut buffer = [0u8; 256];
    if value.len() >= buffer.len() || value.as_bytes().contains(&0) {
        return;
    }
    buffer[..value.len()].copy_from_slice(value.as_bytes());
    if let Some(draw) = api.draw_text {
        unsafe { draw(buffer.as_ptr().cast(), x, y, size, color, align) };
    }
}

fn draw(api: &Api, s: &mut State, click: bool, aspect: f32) {
    let w = (0.60 * aspect).min(0.88);
    let x = (1.0 - w) * 0.5;
    let y = 0.11;
    let h = 0.78;
    rect(api, x, y, w, h, 0x171C26F5);
    rect(api, x, y, w, 0.004, 0xB99AEFFF);
    text(
        api,
        "KeepMyHUD",
        x + 0.020 * aspect,
        y + 0.018,
        0.029,
        0xFFFFFFFF,
        0,
    );
    text(
        api,
        "1.0.2",
        x + w - 0.020 * aspect,
        y + 0.025,
        0.015,
        0xB8BAC8FF,
        2,
    );
    let rows = [
        ("GENERAL", None),
        ("Mod enabled", Some(s.enabled)),
        ("Enable at startup", Some(s.config.startup)),
        ("HUD ELEMENTS", None),
        ("Health", Some(s.config.mask & 4 != 0)),
        ("Stamina", Some(s.config.mask & 8 != 0)),
        ("Focus", Some(s.config.mask & 16 != 0)),
        ("Bank balance", Some(s.config.mask & 2 != 0)),
        ("Cash", Some(s.config.mask & 1 != 0)),
        ("KEY BINDINGS", None),
        ("Settings menu", None),
        ("Toggle mod", None),
    ];
    for (i, (label, value)) in rows.into_iter().enumerate() {
        let ry = y + 0.073 + i as f32 * 0.043;
        let hovered = s.cursor[0] >= x
            && s.cursor[0] <= x + w
            && s.cursor[1] >= ry
            && s.cursor[1] < ry + 0.040;
        let heading = matches!(i, 0 | 3 | 9);
        if !heading
            && (if s.navigation.pointer {
                hovered
            } else {
                s.navigation.selected == i
            })
        {
            rect(
                api,
                x + 0.009 * aspect,
                ry,
                w - 0.018 * aspect,
                0.040,
                0x30374AFF,
            )
        }
        text(
            api,
            label,
            x + 0.020 * aspect,
            ry + 0.008,
            if heading { 0.014 } else { 0.019 },
            if heading { 0xB99AEFFF } else { 0xFFFFFFFF },
            0,
        );
        if let Some(v) = value {
            text(
                api,
                if v { "[ ON ]" } else { "[ OFF ]" },
                x + w - 0.020 * aspect,
                ry + 0.008,
                0.018,
                if v { 0xB99AEFFF } else { 0x959BAAFF },
                2,
            )
        }
        if matches!(i, 10 | 11) {
            let binding = if i == 10 {
                Binding::Menu
            } else {
                Binding::Toggle
            };
            let label = if s.capture == Some(binding) {
                "Press keys...".into()
            } else if i == 10 {
                s.config.menu.label()
            } else {
                s.config.toggle.label()
            };
            text(
                api,
                &label,
                x + w - 0.020 * aspect,
                ry + 0.008,
                0.018,
                0xB99AEFFF,
                2,
            );
        }
        if click && hovered && !heading {
            s.navigation.selected = i;
            activate(s, i, true);
        }
    }
    let by = y + 0.626;
    for (i, label) in ["Reset defaults", "Close"].into_iter().enumerate() {
        let bx = x + 0.020 * aspect + i as f32 * (w * 0.5);
        let bw = w * 0.5 - 0.040 * aspect;
        rect(
            api,
            bx,
            by,
            bw,
            0.044,
            if !s.navigation.pointer && s.navigation.selected == 12 + i {
                0x665080FF
            } else {
                0x424A60FF
            },
        );
        text(api, label, bx + bw * 0.5, by + 0.010, 0.017, 0xFFFFFFFF, 1);
        if click
            && s.cursor[0] >= bx
            && s.cursor[0] <= bx + bw
            && s.cursor[1] >= by
            && s.cursor[1] < by + 0.044
        {
            s.navigation.selected = 12 + i;
            activate(s, 12 + i, true);
        }
    }
    let status = if s.capture.is_some() {
        "Press a combination. Escape cancels."
    } else {
        &s.message
    };
    // Long OS errors remain fully available in the log; keep the panel compact.
    let end = status
        .char_indices()
        .nth(62)
        .map_or(status.len(), |(i, _)| i);
    text(
        api,
        &status[..end],
        x + w * 0.5,
        y + 0.690,
        0.014,
        0xD5C5E2FF,
        1,
    );
    text(
        api,
        if s.mouse && s.caps.controller {
            "Mouse / Arrows / Enter / Esc | D-pad / A / B"
        } else if s.mouse {
            "Mouse / Arrows / Enter / Esc"
        } else if s.caps.controller {
            "Arrows / Enter / Esc | D-pad / A / B | No mouse"
        } else {
            "Arrows / Enter / Esc | Mouse unavailable"
        },
        x + w * 0.5,
        y + 0.735,
        0.012,
        0x959BAAFF,
        1,
    );
    if s.open && s.mouse {
        rect(
            api,
            s.cursor[0],
            s.cursor[1],
            0.010 * aspect,
            0.003,
            0xFFFFFFFF,
        );
        rect(
            api,
            s.cursor[0],
            s.cursor[1],
            0.003 * aspect,
            0.014,
            0xFFFFFFFF,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_cancel_collision_live_changes_and_temporary_toggle() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut s = State {
            config: Config::default(),
            enabled: false,
            open: true,
            capture: Some(Binding::Menu),
            keys: Keys::default(),
            dirty: false,
            path: PathBuf::new(),
            message: String::new(),
            cursor: [0.5, 0.5],
            drain: 0,
            last_tick: 0,
            check_at: 0,
            file_state: None,
            gate_at: 0,
            gate_allowed: false,
            gate_reason: "waiting for gameplay gate",
            lifecycle: Lifecycle::default(),
            caps: Capabilities::default(),
            mouse: false,
            navigation: Navigation::default(),
            ready: crate::notification::Ready::default(),
        };
        for reason in [
            CloseReason::CloseButton,
            CloseReason::Escape,
            CloseReason::MenuHotkey,
            CloseReason::ControllerInput,
            CloseReason::FocusLost,
            CloseReason::GameplayContextLost,
            CloseReason::CaptureExpired,
            CloseReason::CaptureRejected,
            CloseReason::WindowChanged,
            CloseReason::WindowInterrupted,
            CloseReason::OverlayUnavailable,
        ] {
            open(&mut s);
            assert_eq!(s.lifecycle.phase, Phase::Acquiring);
            phase(&mut s, Phase::Open);
            s.capture = Some(Binding::Menu);
            close(&mut s, reason, "test decision");
            assert_eq!(s.lifecycle.last_close, Some(reason));
            assert!(!s.open && s.capture.is_none());
            assert_eq!(
                s.lifecycle.phase,
                if reason.drains() {
                    Phase::Draining
                } else {
                    Phase::Closed
                }
            );
            assert_eq!(s.drain != 0, reason.drains());
            let deadline = s.drain;
            close(&mut s, CloseReason::Escape, "duplicate close");
            assert_eq!(s.lifecycle.last_close, Some(reason));
            assert_eq!(s.drain, deadline);
            phase(&mut s, Phase::Closed);
        }
        AVAILABLE.store(true, Ordering::Release);
        for i in 0..40 {
            let chord = s.config.menu;
            key(&mut s, chord);
            assert_eq!(s.drain, 0);
            assert!(s.open);
            assert!(controller(&mut s, 0xc3, true, false));
            assert!(controller(&mut s, 0xc3, false, true));
            assert!(s.open); // repeats/releases never take over
            if i % 2 == 0 {
                key(&mut s, Chord { mods: 0, key: 0x1b });
                assert_eq!(s.lifecycle.last_close, Some(CloseReason::Escape));
            } else {
                key(&mut s, chord);
                assert_eq!(s.lifecycle.last_close, Some(CloseReason::MenuHotkey));
            }
            assert!(!s.open);
        }
        AVAILABLE.store(false, Ordering::Release);
        // Unsafe context changes cancel an already-running drain too.
        close(&mut s, CloseReason::FocusLost, "focus lost during drain");
        assert_eq!(s.drain, 0);
        assert_eq!(s.lifecycle.phase, Phase::Closed);
        open(&mut s);
        s.capture = Some(Binding::Menu);
        key(&mut s, Chord { mods: 0, key: 0x1b });
        assert!(s.open && s.capture.is_none());
        assert_eq!(s.config, Config::default());
        s.capture = Some(Binding::Menu);
        let toggle = s.config.toggle;
        key(&mut s, toggle);
        assert!(s.capture.is_some() && !s.enabled);
        assert!(!s.dirty);
        let new = Chord::parse("Alt+Shift+Q").unwrap();
        key(&mut s, new);
        assert_eq!(s.config.menu, new);
        assert!(s.dirty && s.open && !s.enabled);
        s.dirty = false;
        key(&mut s, toggle);
        assert!(s.enabled && s.config.startup && !s.dirty);
        let changed = Config {
            startup: false,
            mask: 2,
            ..Config::default()
        };
        apply_external(&mut s, changed.clone());
        assert!(s.enabled && !s.config.startup);
        assert_eq!(s.config, changed);
        let stamp = FEATURE.load(Ordering::Acquire);
        assert!(crate::schema::Component::Bank.requested(stamp));
        assert!(!crate::schema::Component::StatusParent.requested(stamp));
    }
    #[test]
    fn rendered_rows_change_each_option_and_reset_and_close() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        unsafe extern "C" fn register(_: crate::Handle, _: extern "C" fn()) {}
        unsafe extern "C" fn key(_: crate::Keyboard) {}
        unsafe extern "C" fn uint(_: u32) {}
        unsafe extern "C" fn value() -> u32 {
            0
        }
        unsafe extern "C" fn base() -> crate::Handle {
            std::ptr::null_mut()
        }
        unsafe extern "C" fn rect(_: f32, _: f32, _: f32, _: f32, _: u32) {}
        static LAST_TEXT: Mutex<String> = Mutex::new(String::new());
        unsafe extern "C" fn text(v: *const i8, _: f32, _: f32, _: f32, _: u32, _: i32) {
            *LAST_TEXT.lock().unwrap() = unsafe { std::ffi::CStr::from_ptr(v) }
                .to_str()
                .unwrap()
                .into();
        }
        unsafe extern "C" fn notify(_: *const i8) {}
        unsafe extern "C" fn exists(_: u64) -> i32 {
            0
        }
        static REQUESTS: Mutex<Vec<(u64, Vec<u64>)>> = Mutex::new(Vec::new());
        unsafe extern "C" fn init(id: u64) {
            REQUESTS.lock().unwrap().push((id, Vec::new()));
        }
        unsafe extern "C" fn push(cell: u64) {
            REQUESTS.lock().unwrap().last_mut().unwrap().1.push(cell);
        }
        unsafe extern "C" fn call() -> *mut u64 {
            std::ptr::null_mut()
        }
        let api = Api {
            register,
            keyboard: Some(key),
            wait: uint,
            version: value,
            hook_version: value,
            base,
            block_input: Some(uint),
            draw_rect: Some(rect),
            draw_text: Some(text),
            native_exists: exists,
            native_init: init,
            native_push: push,
            notification: Some(notify),
            native_call: call,
            get_pad: None,
            block_key: None,
            game_in_view: None,
            hook_key: None,
        };
        super::text(&api, "Grüße 🐈", 0.0, 0.0, 0.01, 0, 0);
        assert_eq!(&*LAST_TEXT.lock().unwrap(), "Grüße 🐈");
        super::text(&api, "bad\0text", 0.0, 0.0, 0.01, 0, 0);
        assert_eq!(&*LAST_TEXT.lock().unwrap(), "Grüße 🐈");
        super::text(&api, &"x".repeat(255), 0.0, 0.0, 0.01, 0, 0);
        assert_eq!(LAST_TEXT.lock().unwrap().len(), 255);
        super::text(&api, &"y".repeat(256), 0.0, 0.0, 0.01, 0, 0);
        assert_eq!(LAST_TEXT.lock().unwrap().len(), 255);
        DEBUG.store(false, Ordering::Relaxed);
        let counts = input::counts();
        input::suppress(&api);
        assert_eq!(input::counts(), counts);
        let requests = REQUESTS.lock().unwrap();
        assert_eq!(requests.len(), 6);
        assert_eq!(requests[0], (0xf863094301664992, vec![0, 0x07ce1e61, 1]));
        assert_eq!(requests[1], (0xf863094301664992, vec![0, 0xf84fa74f, 1]));
        assert!(requests.iter().all(|(id, args)| *id == 0xf863094301664992
            && args.len() == 3
            && args[0] == 0
            && args[2] == 1));
        drop(requests);
        DEBUG.store(true, Ordering::Relaxed);
        input::suppress(&api);
        assert_eq!(input::counts(), (counts.0 + 6, counts.1 + 6));
        DEBUG.store(false, Ordering::Relaxed);
        let mut s = State {
            config: Config::default(),
            enabled: true,
            open: true,
            capture: None,
            keys: Keys::default(),
            dirty: false,
            path: PathBuf::new(),
            message: String::new(),
            cursor: [0.5, 0.5],
            drain: 0,
            last_tick: 0,
            check_at: 0,
            file_state: None,
            gate_at: 0,
            gate_allowed: false,
            gate_reason: "waiting for gameplay gate",
            lifecycle: Lifecycle::default(),
            caps: Capabilities::default(),
            mouse: false,
            navigation: Navigation::default(),
            ready: crate::notification::Ready::default(),
        };
        for (row, bit) in [(4, 4), (5, 8), (6, 16), (7, 2), (8, 1)] {
            s.cursor = [0.5, 0.11 + 0.073 + row as f32 * 0.043 + 0.020];
            draw(&api, &mut s, true, 9.0 / 16.0);
            assert_eq!(s.config.mask & bit, 0);
            assert!(s.dirty);
        }
        assert_eq!(s.config.mask, 0);
        assert!(!crate::schema::Component::StatusParent.requested(FEATURE.load(Ordering::Acquire)));
        let dir = std::env::temp_dir().join(format!("KeepMyHUD-menu-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        s.path = dir.join("KeepMyHUD.ini");
        phase(&mut s, Phase::Open);
        for i in 0..200 {
            let row = [4, 5, 6, 7, 8][i % 5];
            s.cursor = [0.5, 0.11 + 0.073 + row as f32 * 0.043 + 0.020];
            let before = s.config.mask;
            draw(&api, &mut s, true, 9.0 / 16.0);
            let bit = 1 << [2, 3, 4, 1, 0][i % 5];
            assert_eq!(s.config.mask, before ^ bit);
            persist(&mut s);
            assert!(s.open && !s.dirty);
            assert_eq!(s.lifecycle.phase, Phase::Open);
            assert_eq!(config::load(&s.path).0, s.config);
            assert_eq!(s.file_state, config::file_state(&s.path));
            let same = s.config.clone();
            apply_external(&mut s, same);
            assert!(s.open && s.capture.is_none());
            assert_eq!(s.lifecycle.last_close, None);
        }
        // A coincident VK_GAMEPAD event cannot be identified as mouse-generated
        // by this SDK. Preserve the controller safety behavior and name it.
        assert!(controller(&mut s, 0xc3, false, false));
        assert!(!s.open);
        assert_eq!(s.lifecycle.last_close, Some(CloseReason::ControllerInput));
        assert_eq!(config::load(&s.path).0, s.config);
        std::fs::remove_file(&s.path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        open(&mut s);
        s.cursor = [0.42, 0.11 + 0.626 + 0.020];
        draw(&api, &mut s, true, 9.0 / 16.0);
        assert_eq!(s.config, Config::default());
        assert!(s.enabled);
        s.cursor = [0.59, 0.11 + 0.626 + 0.020];
        draw(&api, &mut s, true, 9.0 / 16.0);
        assert!(!s.open && s.capture.is_none());
    }
    #[test]
    fn exact_interruption_and_timeout_decisions() {
        assert_eq!(interruption_reason(None, 250), None);
        assert_eq!(
            interruption_reason(None, 251),
            Some(CloseReason::CaptureExpired)
        );
        assert_eq!(
            interruption_reason(Some("WM_KILLFOCUS"), 300),
            Some(CloseReason::FocusLost)
        );
        assert_eq!(
            interruption_reason(Some("WM_ACTIVATEAPP inactive"), 0),
            Some(CloseReason::FocusLost)
        );
        assert_eq!(
            interruption_reason(Some("console/reload raw key"), 0),
            Some(CloseReason::WindowInterrupted)
        );
    }
    #[test]
    fn sdk_versions_are_diagnostic_only() {
        use crate::sdk::{Compatibility, classify};

        assert_eq!(classify(0x302), Compatibility::Reviewed);
        assert_eq!(classify(0x601), Compatibility::Reviewed);
        assert_eq!(classify(0x700), Compatibility::Unreviewed);
        assert_eq!(classify(0x1e00), Compatibility::Unreviewed);
        assert_eq!(classify(0x2000), Compatibility::Unreviewed);
    }
}

#[cfg(test)]
mod universal_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    static FLAGS: AtomicUsize = AtomicUsize::new(0);
    static NATIVE: AtomicUsize = AtomicUsize::new(0);
    static BLOCKED: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    static HIGHLIGHT: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" fn register(_: crate::Handle, _: extern "C" fn()) {}
    unsafe extern "C" fn keyboard(_: crate::Keyboard) {}
    unsafe extern "C" fn uint(v: u32) {
        FLAGS.fetch_or(v as usize, Ordering::Relaxed);
    }
    unsafe extern "C" fn value() -> u32 {
        0x901
    }
    unsafe extern "C" fn base() -> crate::Handle {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn rect(_: f32, _: f32, _: f32, _: f32, color: u32) {
        if color == 0x30374aff || color == 0x665080ff {
            HIGHLIGHT.store(true, Ordering::Relaxed);
        }
    }
    unsafe extern "C" fn text(_: *const i8, _: f32, _: f32, _: f32, _: u32, _: i32) {}
    unsafe extern "C" fn notify(_: *const i8) {}
    unsafe extern "C" fn exists(_: u64) -> i32 {
        0
    }
    unsafe extern "C" fn init(_: u64) {
        NATIVE.fetch_add(1, Ordering::Relaxed);
    }
    unsafe extern "C" fn push(_: u64) {}
    unsafe extern "C" fn call() -> *mut u64 {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn pad(_: *mut crate::Pad) -> i32 {
        0
    }
    unsafe extern "C" fn block_key(v: i32) {
        BLOCKED.lock().unwrap().push(v);
    }
    fn api() -> Api {
        Api {
            register,
            keyboard: Some(keyboard),
            wait: uint,
            version: value,
            hook_version: value,
            base,
            block_input: Some(uint),
            draw_rect: Some(rect),
            draw_text: Some(text),
            notification: Some(notify),
            native_exists: exists,
            native_init: init,
            native_push: push,
            native_call: call,
            get_pad: Some(pad),
            block_key: Some(block_key),
            game_in_view: None,
            hook_key: None,
        }
    }
    fn state(api: &Api) -> State {
        State {
            config: Config::default(),
            enabled: true,
            open: false,
            capture: None,
            keys: Keys::default(),
            dirty: false,
            path: PathBuf::new(),
            message: String::new(),
            cursor: [0.5, 0.5],
            drain: 0,
            last_tick: 0,
            check_at: 0,
            file_state: None,
            gate_at: 0,
            gate_allowed: true,
            gate_reason: "test",
            lifecycle: Lifecycle::default(),
            caps: api.menu_capabilities(false, false),
            mouse: false,
            navigation: Navigation::default(),
            ready: crate::notification::Ready::default(),
        }
    }
    fn press(s: &mut State, vk: u32) {
        s.navigation.key_state(vk, false, s.open);
        if let Some(chord) = s.keys.event(vk, false, false) {
            key(s, chord);
        }
        s.navigation.key_state(vk, true, s.open);
        s.keys.event(vk, false, true);
        process_navigation(s);
    }
    fn pad_press(s: &mut State, vk: u32) {
        assert!(controller(s, vk, false, false));
        process_navigation(s);
        controller(s, vk, false, true);
    }
    #[test]
    fn keyboard_and_controller_reach_all_settings_without_mouse() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let api = api();
        let mut s = state(&api);
        open(&mut s);
        assert!(s.caps.menu() && s.caps.controller && !s.mouse);
        FLAGS.store(0, Ordering::Relaxed);
        NATIVE.store(0, Ordering::Relaxed);
        suppress_menu(&api, false);
        assert_eq!(FLAGS.load(Ordering::Relaxed), 3);
        assert_eq!(NATIVE.load(Ordering::Relaxed), 0);
        HIGHLIGHT.store(false, Ordering::Relaxed);
        draw(&api, &mut s, false, 0.56);
        assert!(HIGHLIGHT.load(Ordering::Relaxed));
        press(&mut s, 0x28);
        assert_eq!(s.navigation.selected, 2);
        press(&mut s, 0x27);
        assert!(!s.config.startup);
        for bit in [4, 8, 16, 2, 1] {
            press(&mut s, 0x28);
            press(&mut s, 0x0d);
            assert_eq!(s.config.mask & bit, 0);
            assert!(s.open);
        }
        assert_eq!(s.config.mask, 0);
        press(&mut s, 0x28);
        assert_eq!(s.navigation.selected, 10);
        press(&mut s, 0x0d);
        assert_eq!(s.capture, Some(Binding::Menu));
        key(&mut s, Chord::parse("Alt+Shift+Q").unwrap());
        assert_eq!(s.config.menu.label(), "Shift+Alt+Q");
        s.capture = Some(Binding::Toggle);
        pad_press(&mut s, 0xc4);
        assert!(s.open && s.capture.is_none());
        press(&mut s, 0x28);
        assert_eq!(s.navigation.selected, 11);
        press(&mut s, 0x0d);
        key(&mut s, Chord::parse("Alt+Shift+W").unwrap());
        assert_eq!(s.config.toggle.label(), "Shift+Alt+W");
        let dir = std::env::temp_dir().join(format!("KeepMyHUD-universal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        s.path = dir.join("KeepMyHUD.ini");
        persist(&mut s);
        assert_eq!(config::load(&s.path).0, s.config);
        assert!(s.open);
        press(&mut s, 0x28);
        assert_eq!(s.navigation.selected, 12);
        press(&mut s, 0x0d);
        assert_eq!(s.config, Config::default());
        assert!(s.enabled && s.open);
        persist(&mut s);
        assert_eq!(config::load(&s.path).0, Config::default());
        pad_press(&mut s, 0xcc);
        assert_eq!(s.navigation.selected, 13);
        pad_press(&mut s, 0xc3);
        assert!(!s.open);
        std::fs::remove_file(&s.path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        open(&mut s);
        let enabled = s.enabled;
        pad_press(&mut s, 0xc3);
        assert!(s.open && s.enabled != enabled);
        pad_press(&mut s, 0xc4);
        assert!(!s.open && s.lifecycle.last_close == Some(CloseReason::Escape));
    }
    #[test]
    fn mouse_failure_keeps_menu_and_release_guards_do_not_replay_actions() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut api = api();
        let mut s = state(&api);
        s.caps.mouse = true;
        open(&mut s);
        assert!(s.mouse);
        fallback_mouse(&mut s, "synthetic rejection");
        assert!(s.open && !s.mouse && s.caps.menu());
        s.navigation.selected = 13;
        s.navigation.key_state(0x0d, false, true);
        s.navigation.push(Action::Confirm);
        s.navigation.push(Action::Right);
        let before = s.config.clone();
        process_navigation(&mut s);
        assert!(!s.open && s.config == before && s.navigation.pop().is_none());
        assert!(s.navigation.held());
        BLOCKED.lock().unwrap().clear();
        FLAGS.store(0, Ordering::Relaxed);
        block_held(&api, &s);
        assert_eq!(&*BLOCKED.lock().unwrap(), &[0x0d]);
        assert_eq!(FLAGS.load(Ordering::Relaxed), 0);
        api.block_key = None;
        block_held(&api, &s);
        assert_eq!(FLAGS.load(Ordering::Relaxed), 1);
        close(&mut s, CloseReason::FocusLost, "test");
        assert!(!s.navigation.held() && s.drain == 0);
        open(&mut s);
        controller(&mut s, 0xc7, false, false);
        assert_eq!(s.lifecycle.last_close, Some(CloseReason::ControllerInput));
    }
}

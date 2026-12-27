use crate::{
    Api, FEATURE,
    capabilities::Capabilities,
    config::{self, Config},
    hotkey::{Chord, Keys},
    input,
    navigation::{self, Action, Navigation},
    window,
};
use std::path::{Path, PathBuf};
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
    WindowChanged,
    WindowInterrupted,
    OverlayUnavailable,
    OwnerLost,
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
    tick_gap: u64,
    read_failed: bool,
}
/// Links the live settings to the INI, which other programs can also change.
#[derive(Default)]
struct Sync {
    /// Last settings known to be in the INI. The local changes are the
    /// differences between these and the live settings.
    disk: Config,
    /// Reset defaults replaces every setting, not only the differences.
    reset: bool,
    /// DLL folder, for as long as the INI could not be read at startup.
    unread: Option<PathBuf>,
    retry_at: u64,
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
    drain: u64,
    last_tick: u64,
    check_at: u64,
    file_state: Option<config::Stamp>,
    sync: Sync,
    gate_at: u64,
    gate_allowed: bool,
    gate_reason: &'static str,
    lifecycle: Lifecycle,
    owner: crate::input::Owner,
    caps: Capabilities,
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
pub fn init(dll_folder: &Path) {
    let _ = STATE.set(Mutex::new(initial_state(dll_folder)));
}
fn log_loaded(dll_folder: &Path, loaded: &config::Loaded) {
    for w in &loaded.warnings {
        crate::log(w)
    }
    let config = &loaded.config;
    crate::log(&format!(
        "Configuration loaded: startup={} mask={:05b} menu={} toggle={} debug={}",
        config.startup,
        config.mask,
        config.menu.label(),
        config.toggle.label(),
        config.debug
    ));
    if loaded.path.parent() != Some(dll_folder) {
        crate::log("ConfigFolder is set: using the KeepMyHUD.ini of that folder");
    }
}
fn initial_state(dll_folder: &Path) -> State {
    let mut sync = Sync::default();
    let mut lifecycle = Lifecycle::default();
    let (path, config, file_state) = match config::open(dll_folder) {
        Ok(loaded) => {
            log_loaded(dll_folder, &loaded);
            sync.disk = loaded.config.clone();
            (loaded.path, loaded.config, loaded.stamp)
        }
        Err(e) => {
            crate::log(&format!(
                "Cannot read INI: {e}. Using defaults and retrying; existing file retained."
            ));
            sync.unread = Some(dll_folder.into());
            lifecycle.read_failed = true;
            (PathBuf::new(), Config::default(), None)
        }
    };
    publish(config.startup, config.mask);
    DEBUG.store(config.debug, Ordering::Relaxed);
    State {
        enabled: config.startup,
        config,
        open: false,
        capture: None,
        keys: Keys::default(),
        dirty: false,
        path,
        message: String::new(),
        drain: 0,
        last_tick: crate::now(),
        check_at: 0,
        file_state,
        sync,
        gate_at: 0,
        gate_allowed: false,
        gate_reason: "waiting for gameplay gate",
        lifecycle,
        owner: Default::default(),
        caps: Capabilities::default(),
        navigation: Navigation::default(),
        ready: crate::notification::Ready::default(),
    }
}
pub fn set_capabilities(caps: Capabilities, api: &Api) {
    if let Some(state) = STATE.get()
        && let Ok(mut s) = state.lock()
    {
        s.owner = crate::input::Owner::new(api);
        crate::log(&format!("Menu input ownership: {}", s.owner.mode()));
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
fn owner_allows_input(s: &mut State) -> bool {
    if s.owner.allows(s.open) {
        return true;
    }
    close(s, CloseReason::OwnerLost, "input priority changed");
    s.keys.clear();
    window::capture(false);
    false
}
fn open(s: &mut State) {
    if s.open {
        return;
    }
    if !s.owner.acquire() {
        crate::log("Settings not opened: input owner unavailable");
        owner_allows_input(s);
        return;
    }
    s.open = true;
    s.drain = 0;
    s.navigation.begin();
    s.message.clear();
    phase(s, Phase::Open);
    crate::debug_log!("Settings opened");
}
fn close(s: &mut State, reason: CloseReason, detail: &str) {
    if s.open {
        let now = crate::now();
        s.open = false;
        s.owner.release();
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
            crate::log(&format!(
                "Settings closed: reason={reason:?}; {detail}; phase={:?} tick_gap_ms={} since_tick_ms={} last_save_ms={} since_save_ms={:?}",
                s.lifecycle.phase,
                s.lifecycle.tick_gap,
                now.saturating_sub(s.last_tick),
                s.lifecycle.save_ms,
                (s.lifecycle.saved_at != 0).then(|| now.saturating_sub(s.lifecycle.saved_at)),
            ));
        } else if !matches!(
            reason,
            CloseReason::CloseButton | CloseReason::Escape | CloseReason::MenuHotkey
        ) {
            crate::log(&format!("Settings closed: reason={reason:?}; {detail}"));
        }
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
/// The settings to use, given the ones just read from the INI.
fn merged(s: &State, disk: &Config) -> Config {
    if s.sync.reset {
        s.config.clone()
    } else {
        config::merge(&s.sync.disk, &s.config, disk)
    }
}
/// Reads the INI that was unreadable at startup. False: still unreadable.
fn recover(s: &mut State) -> bool {
    let Some(dll_folder) = s.sync.unread.clone() else {
        return true;
    };
    let Ok(loaded) = config::open(&dll_folder) else {
        return false;
    };
    log_loaded(&dll_folder, &loaded);
    let new = merged(s, &loaded.config);
    // EnabledAtStartup could not apply yet. Keep HUD OFF if the player chose it.
    if s.enabled && !new.startup {
        enabled(s, false);
    }
    apply_external(s, new);
    s.path = loaded.path;
    s.file_state = loaded.stamp;
    s.sync.disk = loaded.config;
    s.sync.unread = None;
    s.lifecycle.read_failed = false;
    true
}
fn retry_save(s: &mut State, detail: &str) {
    s.sync.retry_at = crate::now() + 1000;
    s.message = "INI busy. Changes are live; saving again soon.".into();
    if !s.lifecycle.read_failed {
        crate::log(&format!(
            "Cannot save yet: {detail}. Existing file retained; retrying."
        ));
        s.lifecycle.read_failed = true;
    }
}
fn persist(s: &mut State) {
    if !s.dirty || crate::now() < s.sync.retry_at {
        return;
    }
    if !recover(s) {
        return retry_save(s, "the INI was unreadable at startup and still is");
    }
    let start = DEBUG.load(Ordering::Relaxed).then(crate::now);
    // Start from the file as it is now: another program may have changed it.
    let seen = config::stamp(&s.path).unwrap_or(None);
    let disk = match config::read(&s.path) {
        Ok(disk) => disk,
        Err(e) => return retry_save(s, &e.to_string()),
    };
    let new = match &disk {
        Some(disk) => {
            if disk.stamp != s.file_state {
                for warning in &disk.warnings {
                    crate::log(warning);
                }
            }
            merged(s, &disk.config)
        }
        None => s.config.clone(),
    };
    let result = config::save(&s.path, &new, seen);
    if let Err(e) = &result
        && e.kind() == config::CHANGED
    {
        return retry_save(s, &e.to_string());
    }
    s.dirty = false;
    s.lifecycle.read_failed = false;
    if let Some(start) = start {
        s.lifecycle.saved_at = crate::now();
        s.lifecycle.save_ms = s.lifecycle.saved_at.saturating_sub(start);
    }
    match result {
        Ok(stamp) => {
            apply_external(s, new.clone());
            s.file_state = Some(stamp);
            s.sync.disk = new;
            s.sync.reset = false;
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
    if !owner_allows_input(&mut s) {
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

fn reload_if_changed(s: &mut State) {
    if s.sync.unread.is_some() {
        recover(s);
        return;
    }
    // Local changes waiting to be saved: persist() reads the file and merges.
    if s.dirty || config::stamp(&s.path).is_ok_and(|now| now.is_none() || now == s.file_state) {
        return;
    }
    let loaded = match config::read(&s.path) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => return,
        Err(_) => {
            // Leave the last successful stamp intact so a temporary file lock is retried.
            if !s.lifecycle.read_failed {
                crate::log("Cannot read changed INI. Keeping settings and retrying.");
                s.lifecycle.read_failed = true;
            }
            return;
        }
    };
    for warning in &loaded.warnings {
        crate::log(warning);
    }
    s.sync.disk = loaded.config.clone();
    s.sync.reset = false;
    apply_external(s, loaded.config);
    s.file_state = loaded.stamp;
    s.lifecycle.read_failed = false;
}

fn disable_settings(s: &mut State, reason: CloseReason, detail: &str) {
    AVAILABLE.store(false, Ordering::Release);
    close(s, reason, detail);
    if reason != CloseReason::OverlayUnavailable {
        s.keys.clear();
    }
    window::capture(false);
    persist(s);
}

pub fn tick(api: &Api, overlay_ready: bool) {
    let Some(state) = STATE.get() else { return };
    let Ok(mut s) = state.lock() else { return };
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
        reload_if_changed(&mut s);
    }
    let fg = window::foreground().filter(|_| api.game_in_view.is_none_or(|f| unsafe { f() != 0 }));
    let State { ready, config, .. } = &mut *s;
    ready.tick(api, config, fg, tick, overlay_ready);
    if s.open && window::owner().is_some_and(|h| fg != Some(h)) {
        let reason = if fg.is_none() {
            CloseReason::FocusLost
        } else {
            CloseReason::WindowChanged
        };
        disable_settings(
            &mut s,
            reason,
            &format!("foreground={fg:?} owner={:?}", window::owner()),
        );
        return;
    }
    if overlay_ready && fg.is_some() && (s.open || tick >= s.gate_at) {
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
        disable_settings(&mut s, reason, &detail);
        return;
    }
    if !owner_allows_input(&mut s) {
        persist(&mut s);
        return;
    }
    if s.open && (!window::healthy() && !fg.is_some_and(window::install)) {
        s.message = "Window input unavailable; settings closed".into();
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
    if !block {
        phase(&mut s, Phase::Closed);
    }
    let window_block = (block || s.navigation.held()) && window::healthy();
    window::capture(window_block);
    if block {
        suppress_menu(api, s.caps.controls);
    }
    if s.open {
        process_navigation(&mut s);
        if s.open {
            draw(api, &s, window::aspect());
        }
    }
    // ViceMenu's public per-key guard model: held navigation keys never spill
    // into the game when the menu closes. Older SDKs use the whole-keyboard flag.
    block_held(api, &s);
    persist(&mut s);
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
            s.sync.reset = true;
            s.dirty = true;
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
    while s.open && owner_allows_input(s) {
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

fn draw(api: &Api, s: &State, aspect: f32) {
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
        env!("CARGO_PKG_VERSION"),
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
        let heading = matches!(i, 0 | 3 | 9);
        if !heading && s.navigation.selected == i {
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
            if s.navigation.selected == 12 + i {
                0x665080FF
            } else {
                0x424A60FF
            },
        );
        text(api, label, bx + bw * 0.5, by + 0.010, 0.017, 0xFFFFFFFF, 1);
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
        if s.caps.controller {
            "Arrows / Enter / Esc | D-pad / A / B"
        } else {
            "Arrows / Enter / Esc"
        },
        x + w * 0.5,
        y + 0.735,
        0.012,
        0x959BAAFF,
        1,
    );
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
            open: false,
            capture: None,
            keys: Keys::default(),
            dirty: false,
            path: PathBuf::new(),
            message: String::new(),
            drain: 0,
            last_tick: 0,
            check_at: 0,
            file_state: None,
            sync: Sync::default(),
            gate_at: 0,
            gate_allowed: false,
            gate_reason: "waiting for gameplay gate",
            lifecycle: Lifecycle::default(),
            owner: Default::default(),
            caps: Capabilities::default(),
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
            CloseReason::WindowChanged,
            CloseReason::WindowInterrupted,
            CloseReason::OverlayUnavailable,
        ] {
            open(&mut s);
            assert_eq!(s.lifecycle.phase, Phase::Open);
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
        // MenuKey=None turns off the menu only. The toggle shortcut still works.
        apply_external(
            &mut s,
            Config {
                menu: Chord::NONE,
                ..changed.clone()
            },
        );
        s.open = false;
        AVAILABLE.store(true, Ordering::Release);
        key(&mut s, Config::default().menu);
        assert!(!s.open);
        key(&mut s, toggle);
        assert!(!s.enabled);
        key(&mut s, toggle);
        assert!(s.enabled);
        AVAILABLE.store(false, Ordering::Release);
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
            hook_version: Some(value),
            module: 0,
            owner_push: None,
            owner_pop: None,
            owner_top: None,
            owner_is_top: None,
            feature: None,
            build: None,
            base,
            block_input: Some(uint),
            draw_rect: Some(rect),
            draw_text: Some(text),
            native_exists: exists,
            native_init: init,
            native_push: push,
            text_width: None,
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
        input::suppress(&api);
        let requests = REQUESTS.lock().unwrap();
        assert_eq!(requests.len(), 6);
        assert_eq!(requests[0], (0xf863094301664992, vec![0, 0x07ce1e61, 1]));
        assert_eq!(requests[1], (0xf863094301664992, vec![0, 0xf84fa74f, 1]));
        assert!(requests.iter().all(|(id, args)| *id == 0xf863094301664992
            && args.len() == 3
            && args[0] == 0
            && args[2] == 1));
        drop(requests);
        let mut s = State {
            config: Config::default(),
            enabled: true,
            open: true,
            capture: None,
            keys: Keys::default(),
            dirty: false,
            path: PathBuf::new(),
            message: String::new(),
            drain: 0,
            last_tick: 0,
            check_at: 0,
            file_state: None,
            sync: Sync::default(),
            gate_at: 0,
            gate_allowed: false,
            gate_reason: "waiting for gameplay gate",
            lifecycle: Lifecycle::default(),
            owner: Default::default(),
            caps: Capabilities::default(),
            navigation: Navigation::default(),
            ready: crate::notification::Ready::default(),
        };
        for (row, bit) in [(4, 4), (5, 8), (6, 16), (7, 2), (8, 1)] {
            s.navigation.selected = row;
            draw(&api, &s, 9.0 / 16.0);
            s.navigation.push(Action::Confirm);
            process_navigation(&mut s);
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
            s.navigation.selected = row;
            let before = s.config.mask;
            draw(&api, &s, 9.0 / 16.0);
            s.navigation.push(Action::Confirm);
            process_navigation(&mut s);
            let bit = 1 << [2, 3, 4, 1, 0][i % 5];
            assert_eq!(s.config.mask, before ^ bit);
            persist(&mut s);
            assert!(s.open && !s.dirty);
            assert_eq!(s.lifecycle.phase, Phase::Open);
            assert_eq!(
                config::load(&s.path, Config::default()).unwrap().config,
                s.config
            );
            assert_eq!(s.file_state, config::stamp(&s.path).unwrap());
            let same = s.config.clone();
            apply_external(&mut s, same);
            assert!(s.open && s.capture.is_none());
            assert_eq!(s.lifecycle.last_close, None);
        }
        assert!(controller(&mut s, 0xc3, false, false));
        assert!(!s.open);
        assert_eq!(s.lifecycle.last_close, Some(CloseReason::ControllerInput));
        assert_eq!(
            config::load(&s.path, Config::default()).unwrap().config,
            s.config
        );
        std::fs::remove_file(&s.path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        open(&mut s);
        s.navigation.selected = 12;
        draw(&api, &s, 9.0 / 16.0);
        s.navigation.push(Action::Confirm);
        process_navigation(&mut s);
        assert_eq!(s.config, Config::default());
        assert!(s.enabled);
        s.navigation.selected = 13;
        draw(&api, &s, 9.0 / 16.0);
        s.navigation.push(Action::Confirm);
        process_navigation(&mut s);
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
        unsafe extern "C" fn bridge() -> u32 {
            0x2200
        }
        unsafe extern "C" fn future() -> u32 {
            u32::MAX
        }
        unsafe extern "C" fn available(_: *const i8) -> i32 {
            1
        }
        unsafe extern "C" fn unused() {}
        let mut raw = crate::resolve_with(|_| unused as *const () as usize).unwrap();
        raw.feature = Some(available);
        raw.build = None;
        for version in [
            Some(bridge as unsafe extern "C" fn() -> u32),
            Some(future),
            None,
        ] {
            raw.hook_version = version;
            let caps = crate::sdk::prepare(&raw).unwrap().menu_capabilities(false);
            assert!(caps.menu() && caps.controller);
        }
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
            hook_version: Some(value),
            module: 0,
            owner_push: None,
            owner_pop: None,
            owner_top: None,
            owner_is_top: None,
            feature: None,
            build: None,
            base,
            block_input: Some(uint),
            draw_rect: Some(rect),
            draw_text: Some(text),
            text_width: None,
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
            drain: 0,
            last_tick: 0,
            check_at: 0,
            file_state: None,
            sync: Sync::default(),
            gate_at: 0,
            gate_allowed: true,
            gate_reason: "test",
            lifecycle: Lifecycle::default(),
            owner: crate::input::Owner::new(api),
            caps: api.menu_capabilities(false),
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
    fn keyboard_and_controller_reach_all_settings() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let api = api();
        let mut s = state(&api);
        open(&mut s);
        assert!(s.caps.menu() && s.caps.controller);
        FLAGS.store(0, Ordering::Relaxed);
        NATIVE.store(0, Ordering::Relaxed);
        suppress_menu(&api, false);
        assert_eq!(FLAGS.load(Ordering::Relaxed), 3);
        assert_eq!(NATIVE.load(Ordering::Relaxed), 0);
        HIGHLIGHT.store(false, Ordering::Relaxed);
        draw(&api, &s, 0.56);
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
        assert_eq!(
            config::load(&s.path, Config::default()).unwrap().config,
            s.config
        );
        assert!(s.open);
        press(&mut s, 0x28);
        assert_eq!(s.navigation.selected, 12);
        press(&mut s, 0x0d);
        assert_eq!(s.config, Config::default());
        assert!(s.enabled && s.open);
        persist(&mut s);
        assert_eq!(
            config::load(&s.path, Config::default()).unwrap().config,
            Config::default()
        );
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
    fn release_guards_do_not_replay_actions() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut api = api();
        let mut s = state(&api);
        open(&mut s);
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

    // Simulate another plugin taking priority without removing our entry.
    static TOP: AtomicUsize = AtomicUsize::new(0);
    static PUSHES: AtomicUsize = AtomicUsize::new(0);
    static POPS: AtomicUsize = AtomicUsize::new(0);
    static RESULT: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn owner_push(module: crate::Handle, name: *const i8, mask: u32) -> i32 {
        PUSHES.fetch_add(1, Ordering::Relaxed);
        if module as usize != 42
            || mask != 0
            || name.is_null()
            || unsafe { std::ffi::CStr::from_ptr(name) } != c"KeepMyHUD"
        {
            return 0;
        }
        let result = RESULT.load(Ordering::Relaxed);
        TOP.store(result, Ordering::Relaxed);
        if result == 0 { 0 } else { 7 }
    }
    unsafe extern "C" fn owner_pop(id: i32) -> i32 {
        if id != 7 {
            return 0;
        }
        POPS.fetch_add(1, Ordering::Relaxed);
        let _ = TOP.compare_exchange(7, 0, Ordering::Relaxed, Ordering::Relaxed);
        1
    }
    unsafe extern "C" fn owner_top(_: *mut i8, _: i32) -> i32 {
        TOP.load(Ordering::Relaxed) as i32
    }
    unsafe extern "C" fn owner_is_top(id: i32) -> i32 {
        i32::from(TOP.load(Ordering::Relaxed) == id as usize)
    }
    fn managed() -> Api {
        TOP.store(0, Ordering::Relaxed);
        PUSHES.store(0, Ordering::Relaxed);
        POPS.store(0, Ordering::Relaxed);
        RESULT.store(7, Ordering::Relaxed);
        Api {
            module: 42,
            owner_push: Some(owner_push),
            owner_pop: Some(owner_pop),
            owner_top: Some(owner_top),
            owner_is_top: Some(owner_is_top),
            ..api()
        }
    }

    #[test]
    fn owner_balanced_across_open_close_focus_loss_and_drop() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut s = state(&managed());
        for reason in [
            CloseReason::Escape,
            CloseReason::FocusLost,
            CloseReason::WindowInterrupted,
            CloseReason::CaptureExpired,
            CloseReason::OverlayUnavailable,
        ] {
            open(&mut s);
            open(&mut s);
            assert!(s.open && owner_allows_input(&mut s));
            close(&mut s, reason, "test");
            close(&mut s, reason, "duplicate");
            assert_eq!(TOP.load(Ordering::Relaxed), 0);
        }
        open(&mut s);
        drop(s);
        assert_eq!(PUSHES.load(Ordering::Relaxed), 6);
        assert_eq!(POPS.load(Ordering::Relaxed), 6);
    }
    #[test]
    fn owner_rejects_busy_failed_and_superseded_push() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut s = state(&managed());
        TOP.store(99, Ordering::Relaxed);
        open(&mut s);
        assert!(!s.open);
        assert_eq!(PUSHES.load(Ordering::Relaxed), 0);
        TOP.store(0, Ordering::Relaxed);
        RESULT.store(0, Ordering::Relaxed);
        open(&mut s);
        assert!(!s.open);
        assert_eq!(POPS.load(Ordering::Relaxed), 0);
        RESULT.store(99, Ordering::Relaxed);
        open(&mut s);
        assert!(!s.open);
        assert_eq!(POPS.load(Ordering::Relaxed), 1);
        assert_eq!(TOP.load(Ordering::Relaxed), 99);
    }
    #[test]
    fn priority_loss_cancels_both_devices_and_pending_actions() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut s = state(&managed());
        open(&mut s);
        let before = s.enabled;
        s.navigation.key_state(0x0d, false, true);
        s.navigation.push(Action::Confirm);
        controller(&mut s, 0xcc, false, false);
        assert!(s.navigation.held());
        TOP.store(99, Ordering::Relaxed);
        process_navigation(&mut s);
        assert_eq!(s.lifecycle.last_close, Some(CloseReason::OwnerLost));
        assert!(!s.open && !s.navigation.held() && s.navigation.pop().is_none());
        assert_eq!(s.drain, 0);
        assert_eq!(s.enabled, before);
        assert_eq!(POPS.load(Ordering::Relaxed), 1);
        assert_eq!(TOP.load(Ordering::Relaxed), 99);
        TOP.store(0, Ordering::Relaxed);
        open(&mut s);
        process_navigation(&mut s);
        assert!(s.open && s.enabled == before);
        pad_press(&mut s, 0xc4);
        assert!(!s.open);
        assert_eq!(POPS.load(Ordering::Relaxed), 2);
    }
    #[test]
    fn incomplete_owner_api_never_pushes_without_release() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut api = managed();
        api.owner_pop = None;
        let mut s = state(&api);
        open(&mut s);
        assert!(s.open);
        TOP.store(99, Ordering::Relaxed);
        assert!(!owner_allows_input(&mut s));
        assert!(!s.open);
        assert_eq!(PUSHES.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn hud_only_toggle_survives_ticks_but_not_focus_loss() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut s = state(&api());
        let initial = s.enabled;
        s.keys.event(0x11, false, false);
        disable_settings(&mut s, CloseReason::OverlayUnavailable, "test");
        press(&mut s, 0x77);
        assert_ne!(s.enabled, initial);
        disable_settings(&mut s, CloseReason::FocusLost, "test");
        press(&mut s, 0x77);
        assert_ne!(s.enabled, initial);
    }
    #[test]
    fn reload_retries_after_read_failure_without_another_edit() {
        use std::os::windows::fs::OpenOptionsExt;
        let _serial = crate::TEST_STATE.lock().unwrap();
        let mut s = state(&api());
        s.path = std::env::temp_dir().join(format!("KeepMyHUD-reload-{}.ini", std::process::id()));
        let mut config = s.config.clone();
        config.menu = Chord::parse("Shift+F6").unwrap();
        config::save(&s.path, &config, None).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&s.path)
            .unwrap();
        reload_if_changed(&mut s);
        assert_ne!(s.config, config);
        assert!(s.file_state.is_none());
        drop(lock);
        reload_if_changed(&mut s);
        assert_eq!(s.config, config);
        assert!(s.file_state.is_some());
        std::fs::remove_file(s.path).unwrap();
    }
    /// Another program holds the file: nobody else can read or replace it.
    fn lock(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }
    fn on_disk(path: &Path) -> Config {
        Config::parse(&std::fs::read_to_string(path).unwrap()).0
    }
    #[test]
    fn saving_one_setting_keeps_external_changes() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("KeepMyHUD-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = initial_state(&dir);
        // Native Settings writes the file. KeepMyHUD has not reloaded it yet.
        let external = |c: &Config| std::fs::write(dir.join("KeepMyHUD.ini"), c.ini()).unwrap();
        external(&Config {
            menu: Chord::NONE,
            mask: 30,
            ..Config::default()
        });
        activate(&mut s, 4, false); // Health
        persist(&mut s);
        let expected = Config {
            menu: Chord::NONE,
            mask: 26,
            ..Config::default()
        };
        assert!(!s.dirty);
        assert_eq!(on_disk(&s.path), expected);
        assert_eq!(s.config, expected);
        reload_if_changed(&mut s);
        assert_eq!(s.config, expected);
        // A busy file delays the save. Both changes are there afterwards.
        external(&Config {
            startup: false,
            ..expected.clone()
        });
        let busy = lock(&s.path);
        activate(&mut s, 5, false); // Stamina
        persist(&mut s);
        reload_if_changed(&mut s);
        assert!(s.dirty && s.config.mask == 18);
        drop(busy);
        s.sync.retry_at = 0;
        persist(&mut s);
        let expected = Config {
            startup: false,
            mask: 18,
            ..expected
        };
        assert!(!s.dirty);
        assert_eq!(on_disk(&s.path), expected);
        assert_eq!(s.config, expected);
        // Reset defaults still resets everything, external changes included.
        external(&Config {
            debug: true,
            ..expected
        });
        activate(&mut s, 12, true);
        persist(&mut s);
        assert_eq!(on_disk(&s.path), Config::default());
        assert_eq!(s.config, Config::default());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ini_locked_at_startup_is_recovered_without_another_edit() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        let root = std::env::temp_dir().join(format!("KeepMyHUD-locked-{}", std::process::id()));
        let (mods, plugins) = (root.join("mods"), root.join("plugins"));
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::create_dir_all(&plugins).unwrap();
        let beside = mods.join("KeepMyHUD.ini");
        let shared = plugins.join("KeepMyHUD.ini");
        let player = Config {
            startup: false,
            mask: 3,
            menu: Chord::NONE,
            ..Config::default()
        };
        // Alone, then shared through ConfigFolder with either file locked.
        for (folder, active, locked) in [
            ("", &beside, &beside),
            ("..\\plugins", &shared, &beside),
            ("..\\plugins", &shared, &shared),
        ] {
            for edit in [false, true] {
                std::fs::write(&shared, player.ini()).unwrap();
                let first = Config {
                    folder: folder.into(),
                    ..player.clone()
                };
                std::fs::write(&beside, first.ini()).unwrap();
                let before = std::fs::read(active).unwrap();
                let busy = lock(locked);
                let mut s = initial_state(&mods);
                assert_eq!(s.config, Config::default());
                assert!(s.file_state.is_none());
                if edit {
                    activate(&mut s, 8, false); // Cash
                }
                persist(&mut s);
                reload_if_changed(&mut s);
                assert_eq!((s.config.menu, s.dirty), (Config::default().menu, edit));
                drop(busy);
                assert_eq!(std::fs::read(active).unwrap(), before);
                reload_if_changed(&mut s);
                s.sync.retry_at = 0;
                persist(&mut s);
                let expected = Config {
                    mask: if edit { 2 } else { 3 },
                    ..player.clone()
                };
                assert_eq!(s.config, expected);
                assert_eq!(on_disk(active), expected);
                assert_eq!(
                    s.path.canonicalize().unwrap(),
                    active.canonicalize().unwrap()
                );
                assert!(!s.enabled && !s.dirty);
                assert_eq!(s.file_state, config::stamp(active).unwrap());
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

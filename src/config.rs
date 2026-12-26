use crate::hotkey::Chord;
use std::io::Write;
use std::path::Path;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub startup: bool,
    pub mask: u8,
    pub menu: Chord,
    pub toggle: Chord,
    pub debug: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            startup: true,
            mask: 31,
            menu: Chord { mods: 1, key: 0x76 },
            toggle: Chord { mods: 1, key: 0x77 },
            debug: false,
        }
    }
}
impl Config {
    pub fn parse(s: &str) -> (Self, Vec<String>) {
        let mut c = Self::default();
        let mut warnings = Vec::new();
        let mut section = String::new();
        for (i, line) in s.lines().enumerate() {
            let line = line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                warnings.push(format!("INI line {}: expected key=value", i + 1));
                continue;
            };
            let value = value.split([';', '#']).next().unwrap().trim();
            let key = key.trim().to_ascii_lowercase();
            let boolean = || match value.to_ascii_lowercase().as_str() {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err("expected true/false".to_string()),
            };
            let result = match (section.as_str(), key.as_str()) {
                ("general", "enabledatstartup") => {
                    let value = boolean();
                    c.startup = *value.as_ref().unwrap_or(&false);
                    value.map(|_| ())
                }
                ("general", "menukey") => Chord::parse(value).map(|v| c.menu = v),
                ("general", "togglekey") => Chord::parse(value).map(|v| c.toggle = v),
                ("logging", "debug") => boolean().map(|v| c.debug = v),
                ("hud", name) => {
                    if let Some(index) = ["cash", "bankbalance", "health", "stamina", "focus"]
                        .iter()
                        .position(|v| *v == name)
                    {
                        let value = boolean();
                        let v = *value.as_ref().unwrap_or(&false);
                        if v {
                            c.mask |= 1 << index
                        } else {
                            c.mask &= !(1 << index)
                        }
                        value.map(|_| ())
                    } else {
                        Ok(())
                    }
                }
                _ => Ok(()),
            };
            if let Err(e) = result {
                warnings.push(format!(
                    "INI line {} ({key}): {e}; invalid booleans disabled, invalid bindings retain defaults/previous value",
                    i + 1
                ));
            }
        }
        if c.menu == c.toggle {
            warnings.push("MenuKey and ToggleKey collide; restoring both default bindings".into());
            c.menu = Self::default().menu;
            c.toggle = Self::default().toggle
        }
        (c, warnings)
    }
    pub fn ini(&self) -> String {
        let b = |bit| self.mask & bit != 0;
        format!(
            "; KeepMyHUD {}\n; Runtime ON/OFF does not change EnabledAtStartup.\n; Chords use Ctrl/Shift/Alt plus one main key. Escape cancels capture.\n; BMT ATM editing keys are rejected; arbitrary other mods may conflict.\n; Changes in the menu apply live; external edits reload once per second.\n[General]\nEnabledAtStartup={}\nMenuKey={}\nToggleKey={}\n\n[HUD]\nHealth={}\nStamina={}\nFocus={}\nBankBalance={}\nCash={}\n\n[Logging]\nDebug={}\n",
            env!("CARGO_PKG_VERSION"),
            self.startup,
            self.menu.label(),
            self.toggle.label(),
            b(4),
            b(8),
            b(16),
            b(2),
            b(1),
            self.debug
        )
    }
}
pub fn load(path: &Path) -> (Config, Vec<String>) {
    match std::fs::read_to_string(path) {
        Ok(s) => Config::parse(&s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let c = Config::default();
            let warnings = save(path, &c)
                .err()
                .map(|e| format!("Cannot create INI: {e}"))
                .into_iter()
                .collect();
            (c, warnings)
        }
        Err(e) => (
            Config::default(),
            vec![format!(
                "Cannot read INI: {e}; using defaults, existing file retained"
            )],
        ),
    }
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}
pub fn save(path: &Path, c: &Config) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let temp = path.with_extension("ini.tmp");
    // create_new never truncates an unrelated or leftover temporary file.
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = (|| {
        f.write_all(c.ini().as_bytes())?;
        f.sync_all()?;
        drop(f);
        let from: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 1 | 8) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

pub fn file_state(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ini_defaults_invalid_values_roundtrip_and_persistence() {
        let (c, w) = Config::parse(
            "[General]\nEnabledAtStartup=false\nMenuKey=Shift+Q\nToggleKey=Shift+Q\n[HUD]\nHealth=false\nCash=wrong\n[Logging]\nDebug=true",
        );
        assert!(!c.startup && c.debug);
        assert_eq!(c.mask, 26);
        assert_eq!(w.len(), 2);
        assert_eq!(c.menu, Config::default().menu);
        assert_eq!(Config::parse(&c.ini()).0, c);
        assert_eq!(
            Config::parse(include_str!("../KeepMyHUD.ini")).0,
            Config::default()
        );
        assert!(
            !Config::parse("[General]\nEnabledAtStartup=broken")
                .0
                .startup
        );
        let dir =
            std::env::temp_dir().join(format!("KeepMyHUD-config-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("KeepMyHUD.ini");
        assert_eq!(load(&path).0, Config::default());
        save(&path, &c).unwrap();
        assert_eq!(load(&path).0, c);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(load(&path).0, c);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(path.with_extension("ini.tmp"), "occupied").unwrap();
        assert!(save(&path, &Config::default()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        for f in [path.with_extension("ini.tmp"), path] {
            std::fs::remove_file(f).unwrap()
        }
        std::fs::remove_dir(dir).unwrap();
    }
}

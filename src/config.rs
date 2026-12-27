use crate::hotkey::Chord;
use std::io::Write;
use std::path::{Path, PathBuf};
const FILE: &str = "KeepMyHUD.ini";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub startup: bool,
    pub mask: u8,
    pub menu: Chord,
    pub toggle: Chord,
    pub debug: bool,
    /// Only followed in the INI beside the DLL. Empty: use that INI.
    pub folder: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            startup: true,
            mask: 31,
            menu: Chord { mods: 1, key: 0x76 },
            toggle: Chord { mods: 1, key: 0x77 },
            debug: false,
            folder: String::new(),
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
                ("general", "configfolder") => {
                    c.folder = value.trim_matches('"').into();
                    Ok(())
                }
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
        if c.menu == c.toggle && c.menu != Chord::NONE {
            warnings.push("MenuKey and ToggleKey collide; restoring both default bindings".into());
            c.menu = Self::default().menu;
            c.toggle = Self::default().toggle
        }
        (c, warnings)
    }
    pub fn ini(&self) -> String {
        let b = |bit| self.mask & bit != 0;
        let folder = if self.folder.is_empty() {
            String::new()
        } else {
            format!("ConfigFolder={}\n", self.folder)
        };
        format!(
            "; KeepMyHUD {}\n; Runtime ON/OFF does not change EnabledAtStartup.\n; Chords use Ctrl/Shift/Alt plus one main key. Escape cancels capture.\n; BMT ATM editing keys are rejected; arbitrary other mods may conflict.\n; Changes in the menu apply live; external edits reload once per second.\n[General]\nEnabledAtStartup={}\nMenuKey={}\nToggleKey={}\n{folder}\n[HUD]\nHealth={}\nStamina={}\nFocus={}\nBankBalance={}\nCash={}\n\n[Logging]\nDebug={}\n",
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
/// Identifies one version of the file on disk.
pub type Stamp = (std::time::SystemTime, u64);
pub struct Loaded {
    pub path: PathBuf,
    pub config: Config,
    pub warnings: Vec<String>,
    /// None: there is no file, and it could not be created.
    pub stamp: Option<Stamp>,
}
/// Finds the one INI in use, starting from the DLL folder, and loads it.
pub fn open(dll_folder: &Path) -> std::io::Result<Loaded> {
    let first = load(&dll_folder.join(FILE), Config::default())?;
    if first.config.folder.is_empty() {
        return Ok(first);
    }
    let path = dll_folder.join(&first.config.folder).join(FILE);
    // A new file starts with the settings the player already has.
    let initial = Config {
        folder: String::new(),
        ..first.config
    };
    let mut loaded = load(&path, initial)?;
    loaded.warnings.splice(0..0, first.warnings);
    Ok(loaded)
}
/// A missing file is created from `initial`. A file that exists but cannot be
/// read is an error: the caller must not treat it as loaded.
pub fn load(path: &Path, initial: Config) -> std::io::Result<Loaded> {
    let seen = stamp(path)?;
    if let Some(loaded) = read(path)? {
        return Ok(loaded);
    }
    let (stamp, warnings) = match save(path, &initial, seen) {
        Ok(stamp) => (Some(stamp), Vec::new()),
        Err(e) if e.kind() == CHANGED => return Err(e),
        Err(e) => (None, vec![format!("Cannot create INI: {e}")]),
    };
    Ok(Loaded {
        path: path.into(),
        config: initial,
        warnings,
        stamp,
    })
}
/// Another program wrote the file meanwhile. Reading it again solves this.
pub const CHANGED: std::io::ErrorKind = std::io::ErrorKind::WouldBlock;
fn changed(detail: &str) -> std::io::Error {
    std::io::Error::new(CHANGED, detail)
}
/// None: no file, or an empty one. Neither holds any setting.
pub fn read(path: &Path) -> std::io::Result<Option<Loaded>> {
    let Some(stamp) = stamp(path)? else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path)?;
    if self::stamp(path)? != Some(stamp) {
        return Err(changed("the file changed while it was read"));
    }
    if text.trim().is_empty() {
        // Some editors empty the file just before they write it.
        if stamp.0.elapsed().is_ok_and(|age| age.as_secs() < 2) {
            return Err(changed("the file is being written"));
        }
        return Ok(None);
    }
    let (config, warnings) = Config::parse(&text);
    Ok(Some(Loaded {
        path: path.into(),
        config,
        warnings,
        stamp: Some(stamp),
    }))
}
/// Applies to `disk` only what changed from `base` to `local`.
pub fn merge(base: &Config, local: &Config, disk: &Config) -> Config {
    fn pick<T: PartialEq + Clone>(base: &T, local: &T, disk: &T) -> T {
        if local != base { local } else { disk }.clone()
    }
    let edited = base.mask ^ local.mask;
    let mut merged = Config {
        startup: pick(&base.startup, &local.startup, &disk.startup),
        mask: (local.mask & edited) | (disk.mask & !edited),
        menu: pick(&base.menu, &local.menu, &disk.menu),
        toggle: pick(&base.toggle, &local.toggle, &disk.toggle),
        debug: pick(&base.debug, &local.debug, &disk.debug),
        folder: pick(&base.folder, &local.folder, &disk.folder),
    };
    // One shortcut chosen here, the same one chosen for the other action in
    // the file: keep the pair of the file, which is known to be valid.
    if merged.menu == merged.toggle && merged.menu != Chord::NONE {
        merged.menu = disk.menu;
        merged.toggle = disk.toggle;
    }
    merged
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}
/// Replaces the version of the file identified by `expected`, and no other.
pub fn save(path: &Path, c: &Config, expected: Option<Stamp>) -> std::io::Result<Stamp> {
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
        // Renaming keeps this stamp, so a later external write is still noticed.
        let saved = stamp(&temp)?.ok_or(std::io::ErrorKind::NotFound)?;
        if stamp(path)? != expected {
            return Err(changed("the file changed during the save"));
        }
        let from: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 1 | 8) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(saved)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

pub fn stamp(path: &Path) -> std::io::Result<Option<Stamp>> {
    match std::fs::metadata(path) {
        Ok(m) => Ok(Some((m.modified()?, m.len()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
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
        assert_eq!(
            load(&path, Config::default()).unwrap().config,
            Config::default()
        );
        save(&path, &c, stamp(&path).unwrap()).unwrap();
        assert_eq!(load(&path, Config::default()).unwrap().config, c);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(load(&path, Config::default()).unwrap().config, c);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(path.with_extension("ini.tmp"), "occupied").unwrap();
        assert!(save(&path, &Config::default(), stamp(&path).unwrap()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        for f in [path.with_extension("ini.tmp"), path] {
            std::fs::remove_file(f).unwrap()
        }
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn shortcuts_can_be_none() {
        let (c, w) = Config::parse("[General]\nMenuKey=None\n");
        assert!(w.is_empty());
        assert_eq!(c.menu, Chord::NONE);
        assert_eq!(c.toggle, Config::default().toggle);
        let (c, w) = Config::parse("[General]\nMenuKey=None\nToggleKey=none\n");
        assert!(w.is_empty());
        assert_eq!((c.menu, c.toggle), (Chord::NONE, Chord::NONE));
        assert_eq!(Config::parse(&c.ini()).0, c);
    }
    #[test]
    fn config_folder_selects_one_ini() {
        let root =
            std::env::temp_dir().join(format!("KeepMyHUD-folder-test-{}", std::process::id()));
        let (mods, plugins) = (root.join("mods"), root.join("plugins"));
        std::fs::create_dir_all(&mods).unwrap();
        // Without the setting: the INI beside the DLL.
        let Loaded {
            path,
            config: c,
            warnings: w,
            ..
        } = open(&mods).unwrap();
        assert_eq!((path, c), (mods.join(FILE), Config::default()));
        assert!(w.is_empty());
        let text =
            "[General]\nToggleKey=Ctrl+F9\nConfigFolder=..\\plugins ; shared\n[HUD]\nCash=false\n";
        std::fs::write(mods.join(FILE), text).unwrap();
        // A missing folder is reported. The settings already made still apply.
        let Loaded {
            config: c,
            warnings: w,
            ..
        } = open(&mods).unwrap();
        assert_eq!((c.mask, w.len()), (30, 1));
        // The new file starts with those settings, and the first file is left alone.
        std::fs::create_dir_all(&plugins).unwrap();
        let Loaded {
            path,
            config: first,
            warnings: w,
            ..
        } = open(&mods).unwrap();
        assert!(w.is_empty());
        assert_eq!((first.mask, first.toggle.label().as_str()), (30, "Ctrl+F9"));
        assert!(first.folder.is_empty());
        save(&path, &Config::default(), stamp(&path).unwrap()).unwrap();
        assert_eq!(open(&mods).unwrap().config, Config::default());
        assert_eq!(std::fs::read_to_string(mods.join(FILE)).unwrap(), text);
        // The setting survives a save of the file that holds it.
        let c = Config::parse(text).0;
        assert_eq!(c.folder, "..\\plugins");
        assert_eq!(Config::parse(&c.ini()).0, c);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn merge_keeps_both_sides_and_never_collides() {
        let base = Config::default();
        let local = Config {
            mask: base.mask & !4,
            toggle: Chord::parse("Ctrl+F9").unwrap(),
            ..base.clone()
        };
        let disk = Config {
            startup: false,
            mask: base.mask & !1,
            menu: Chord::NONE,
            debug: true,
            folder: "..\\plugins".into(),
            ..base.clone()
        };
        let expected = Config {
            mask: base.mask & !5,
            toggle: local.toggle,
            ..disk.clone()
        };
        assert_eq!(merge(&base, &local, &disk), expected);
        // Without a local change, the file wins everywhere.
        assert_eq!(merge(&base, &base, &disk), disk);
        // The same shortcut on both sides: the file keeps its valid pair.
        let disk = Config {
            menu: local.toggle,
            ..base.clone()
        };
        let merged = merge(&base, &local, &disk);
        assert_eq!((merged.menu, merged.toggle), (disk.menu, disk.toggle));
        assert_eq!(merged.mask, local.mask);
    }
    #[test]
    fn save_never_replaces_a_version_it_has_not_seen() {
        let path = std::env::temp_dir().join(format!("KeepMyHUD-stamp-{}.ini", std::process::id()));
        let c = Config::default();
        let seen = save(&path, &c, None).unwrap();
        assert_eq!(stamp(&path).unwrap(), Some(seen));
        let external = "[General]\nMenuKey=None\n";
        std::fs::write(&path, external).unwrap();
        for expected in [Some(seen), None] {
            assert_eq!(save(&path, &c, expected).unwrap_err().kind(), CHANGED);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), external);
        }
        assert!(!path.with_extension("ini.tmp").exists());
        // Just emptied: wait for the content. Empty for longer: no settings.
        std::fs::write(&path, "").unwrap();
        assert_eq!(read(&path).err().unwrap().kind(), CHANGED);
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        assert!(read(&path).unwrap().is_none());
        assert_eq!(load(&path, c.clone()).unwrap().config, c);
        assert_eq!(read(&path).unwrap().unwrap().config, c);
        std::fs::remove_file(path).unwrap();
    }
}

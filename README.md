# KeepMyHUD 1.1.0

Keep GTA VI's original health, stamina, focus, bank balance and cash indicators visible. Configure each separately. Original values, animations and higher-priority HUD suppression remain in control. No replacement HUD or input simulation.

[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20me-FF5E5B?style=for-the-badge&logo=ko-fi&logoColor=white)](https://ko-fi.com/neocromicon)

## Features

- Five independent HUD options, in-game settings and configurable hotkeys.
- Key binding capture, reset defaults, automatic saving and external INI live reload.
- Runner-independent keyboard navigation and optional controller navigation.
- Startup notification with the current shortcuts when available.
- Optional settings rows in the game's own settings menu through Native Settings.
- Compatibility with unchanged BetterMoneyTransfer in the tested environment.

## Requirements and compatibility

Windows x64. Install VODKA and ViceHook or a compatible bridge separately. Supported game: **Xbox Series version 1.0.2.1 / build 1794606036**.

The HUD requires the exact supported game build, original signatures and runtime UI shape. Unknown game builds and code conflicts remain rejected independently of SDK compatibility.

KeepMyHUD uses the public ViceHook API. You can use stock ViceHook or the ViceHook compatibility bridge included with VISE. If the bridge is already active, you do not need a second ViceHook installation.

The DLL resolves exports dynamically and checks available features with `getHookFeature` on the script fiber when supported. Older providers use export checks. The version and build in KeepMyHUD.log help identify your setup. A version number alone never triggers a warning or blocks startup. Missing required functions, unsupported game builds and hook conflicts still stop initialization.

The menu uses ViceHook drawing, keyboard and input blocking. Controller navigation also requires getPadState and a compatible controller. Missing optional menu features leave the HUD available.

KeepMyHUD.log reports the input ownership mode.

- **managed** — KeepMyHUD requests input priority while settings are open. Another registered owner takes priority over KeepMyHUD hotkeys. If another menu takes over, settings close and queued navigation is cleared.
- **observe only** — KeepMyHUD can detect another owner but cannot safely register its own. It leaves the owner stack unchanged.
- **legacy** — Owner queries are unavailable. Avoid opening multiple menus together.

These checks depend on other plugins participating in the same SDK owner stack. Keyboard and controller blocking remains frame-based.

Use the keyboard or controller to navigate settings. The menu does not capture the mouse. Mouse input can still reach the game and move the camera.

Input suppression relies on the SDK contract and the chained game-window input path, not a universal engine input API. Custom runners that bypass those paths are not certified. Original game-build, PE, code, UI-shape and foreground/context checks remain. Runner settings are never changed. Native VISE loading is not implemented.

## Installation

1. Exit the game completely.
2. Install VODKA and a ViceHook provider (stock ViceHook or a compatible bridge).
3. Extract KeepMyHUD.dll and the sample KeepMyHUD.ini into VODKA's mods directory for a new installation. Leave the provider in its own installation directory.
4. Start the game. Ready messages show the current shortcuts; settings become available during suitable gameplay.

Keep one KeepMyHUD DLL only. Remove older KeepMyHUD-Probe DLLs. Restart the game after replacing the DLL. Hooks and the module remain loaded until process exit.

Ready notifications use showNotification after the game window has held focus for at least half a second. No separate overlay window is required. KeepMyHUD prefers getTextWidth and falls back to Windows text measurement. Shortcuts are abbreviated or omitted if space is limited. Debug logs record the request. The SDK does not confirm display.

## Updating

Exit the game, replace KeepMyHUD.dll and **keep your personal KeepMyHUD.ini**. Its format is unchanged. The included sample is for new installations. Restart the game.

## Controls and settings

| Default shortcut | Action |
|---|---|
| Ctrl+F7 | Open/close settings |
| Ctrl+F8 | Toggle HUD persistence for this session |
| Up / Down | Select an actionable row (headings are skipped) |
| Left / Right | Change the selected toggle |
| Enter | Activate selection, edit binding, reset defaults or close |
| Escape | Cancel key capture, otherwise close settings |
| D-pad / A / B | Navigate / confirm / back when controller navigation is available |

Select options with the keyboard or controller. Changes apply and save immediately. Activate a binding, then press a supported keyboard combination; Escape or controller B cancels. Reset defaults restores the shipped configuration. Startup and all five HUD options default ON; Debug defaults OFF. The session toggle does not rewrite the startup preference.

Held navigation keys/buttons remain suppressed until release; focus/context loss clears them. Supported D-pad/A/B input navigates rather than closing settings. Unsupported pad buttons, sticks or triggers return to game control by closing settings. This is not a full gamepad neutralization API. The world continues while settings are open. Original Parent/Hard-Hide priorities can still hide an element.

## INI configuration

KeepMyHUD.ini sits beside the DLL, unless ConfigFolder names another folder. External edits reload approximately once per second. Saving from the KeepMyHUD menu writes only the settings changed there and keeps newer external edits. Reset defaults replaces every setting.

If another program locks the INI, KeepMyHUD keeps the file as it is and tries again every second. When this happens at startup, the default settings apply until the file can be read.

```ini
[General]
EnabledAtStartup=true
MenuKey=Ctrl+F7
ToggleKey=Ctrl+F8

[HUD]
Health=true
Stamina=true
Focus=true
BankBalance=true
Cash=true

[Logging]
Debug=false
```

Hotkeys accept Ctrl/Shift/Alt plus one letter, digit, F1-F24, Space, Home, End, PageUp, PageDown or Delete, subject to reserved-key checks. Bindings must differ. None turns a shortcut off: MenuKey=None disables the KeepMyHUD menu and leaves the toggle shortcut working. Escape, Insert, Windows shortcuts and conflicting BetterMoneyTransfer ATM editing combinations are rejected. Invalid booleans are disabled; invalid bindings retain valid defaults, with a log warning.

ConfigFolder is optional and read at startup. Add it under `[General]` in the INI beside the DLL, with the game closed. A relative folder starts from the DLL folder. KeepMyHUD then reads and saves only the KeepMyHUD.ini of that folder, and creates it from your current settings if it is missing. The folder itself must exist. In the INI beside the DLL, only ConfigFolder still counts.

## Native Settings (optional)

[Native Settings](https://gitlab.com/rdtg/native-settings) 0.2.2 or later can show the KeepMyHUD options in the game's own settings menu. KeepMyHUD does not need it. Both menus can be used, because they change the same INI.

1. Exit the game.
2. Copy the section from [NativeSettings-KeepMyHUD.xml](NativeSettings-KeepMyHUD.xml) inside a tab of your NativeSettings.xml.
3. Native Settings uses the KeepMyHUD.ini beside NativeSettings.xml. If KeepMyHUD.dll is in another folder, name that folder in the INI beside the DLL. For example, with the DLL in `mods` and Native Settings in `plugins`:

   ```ini
   [General]
   ConfigFolder=..\plugins
   ```

4. Start the game. To keep only the Native Settings rows, set the KeepMyHUD menu shortcut to None.

Changes apply within a second, except Enable at startup, which applies at the next launch.

## Uninstallation

Exit the game, remove KeepMyHUD.dll and optionally its INI/log. Keep ViceHook and BetterMoneyTransfer files.

## Troubleshooting and known limitations

- Read KeepMyHUD.log beside the DLL for initialization, unsupported game builds, conflicts, save errors or unexpected closures.
- If the menu APIs or game-window path are unavailable, edit the INI.
- A conflicting window procedure or unavailable gameplay context can prevent settings opening.
- Save failures: check directory permissions and a possible stale KeepMyHUD.ini.tmp. Back up files before removing a stale temporary file with the game closed.
- ViceMenu defaults to F4 plus navigation keys; KeepMyHUD defaults to Ctrl+F7/Ctrl+F8. ViceMenu routes keys without distinguishing Ctrl/Alt, so avoid sharing its main keys even with modifiers. User-defined ViceMenu/Lua hotkeys can also conflict. blockGameInput/blockGameKey block the game, not another plugin's keyboard callback.
- ViceHook 0.9.1 can rebind its console/reload keys. Those presses do not reach plugin handlers. Keep distinct bindings in both mods; KeepMyHUD observes compatible getHookKey values for interruption handling, but its binding validator cannot discover all ViceMenu assignments. Do not open both menus together. No runner or plugin settings are changed automatically.
- Some runners also reserve main keys irrespective of modifiers (for example VODKA 0.7.1 handles F8 in its own window path). Avoid conflicting hotkeys; this update does not edit runner bindings.
- For support, set Debug=true, reproduce briefly, and supply full KeepMyHUD and ViceHook logs. Debug records aggregates/transitions, never continuous frame/packet logs. Counters cover debug-enabled intervals, not complete frame coverage. Return Debug to false afterward.
- Single-player use. No game values, reveal timers, camera angles or runner settings are modified.

## Validation

The development build used for 1.1.0 passed 30 in-game checks on Windows x64 with VODKA Continued 1.1.1, VISE 1.0.1 and its ViceHook 0.34.0 bridge. The checks covered startup, HUD options, keyboard and controller navigation, menu priority, focus loss and saving.

The final 1.1.0 DLL passed all seven in-game smoke checks in the same environment. The game started successfully, both startup messages appeared, the HUD stayed visible, Ctrl+F7 and Ctrl+F8 worked, and keyboard and controller navigation worked. F4 opened ViceMenu and F5 opened VISE Mod Menu with the tested key assignments. The log confirmed managed input ownership and ViceHook feature checks without an SDK version warning.

All 42 automated tests passed. Other SDK and runner combinations may behave differently.

## License and credits

MIT, copyright 2026 neocromicon; see LICENSE. MinHook v1.3.3 is statically linked. ViceHook supplies plugin/drawing/input APIs; VODKA supplies the runner. BetterMoneyTransfer was a technical compatibility reference. Neither runtime nor other mods are bundled. Full notices are in THIRD-PARTY-NOTICES.md.

Unofficial independent project, not affiliated with Rockstar Games or Take-Two Interactive.

## Building from source

Requirements:

- Windows x64
- Git
- Rust (MSVC toolchain)
- Visual Studio 2022 Build Tools with C++ support
- CMake

Run the following commands in PowerShell from the repository root:

```powershell
rustup target add x86_64-pc-windows-msvc
git clone https://github.com/TsudaKageyu/minhook.git _build/minhook-src
git -C _build/minhook-src checkout --detach 9fbd087432700d73fc571118d6a9697a36443d88
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

The compiled DLL and configuration files will be available in `dist/`.

To create the Windows x64 ZIP and SHA256SUMS.txt, run python tools/package_release.py with Python 3.11 or newer after the build. The package uses the repository sample INI. Keep personal settings outside dist/.

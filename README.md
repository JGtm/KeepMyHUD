# KeepMyHUD 1.0.1

Keep GTA VI's original health, stamina, focus, bank balance and cash indicators visible. Configure each separately. Original values, animations and higher-priority HUD suppression remain in control. No replacement HUD or input simulation.

## Features

- Five independent HUD options, in-game settings and configurable hotkeys.
- Key binding capture, reset defaults, automatic saving and external INI live reload.
- Runner-independent keyboard navigation and optional controller navigation.
- Mouse menu control with camera isolation when a verified mouse backend is available.
- Two early ready notifications using the current shortcuts.
- Compatibility with unchanged BetterMoneyTransfer in the tested environment.

## Requirements and compatibility

Windows x64. Install VODKA and stock ViceHook separately. Supported game: **Xbox Series version 1.0.2.1 / build 1794606036**. KeepMyHUD 1.0.1 initialization is confirmed with ViceHook 0.6.1 and 0.9.1 on VODKA 0.7.0. Keyboard navigation is practically accepted with the mouse backend unavailable. The verified mouse-isolation reference remains VODKA 0.6.3 / ViceHook 0.6.1 / NativeAim. Controller navigation is implemented, without an additional in-game verification claim.

The HUD requires the exact supported game build, original signatures and runtime UI shape. Unknown game builds and code conflicts remain rejected independently of SDK compatibility.

| ViceHook | Compatibility evidence |
|---|---|
| 0.3.2 | Existing legacy SDK support retained; no new full-menu claim |
| 0.6.1 | 1.0.1 initialization confirmed; original mouse reference is 1.0.0 / VODKA 0.6.3 |
| 0.9.0 | Published ABI/implementation reviewed and official exports checked; no separate in-game confirmation |
| 0.9.1 | Supported; 1.0.1 initialization and keyboard-navigation acceptance confirmed |
| Later 0.9.x patches | Provisionally admitted with an unreviewed-version warning and every core export present; not individually ABI-/semantics-verified |
| Other SDK families | Rejected until reviewed; no unrestricted minimum-version rule |

An export name alone does not establish ABI compatibility. Reviewed 0.9.0/0.9.1 implementations preserve the required contracts. The limited 0.9 patch-family policy expects patch continuity, but cannot prove a future patch preserves it; unknown minor/major families remain disabled. Identical-version forks are not automatically certified.

Menu rendering and keyboard navigation no longer require a runner-specific mouse hook. They use the public ViceHook drawing, keyboard and input-blocking contracts. Controller navigation is enabled when the compatible pad API and event/blocking path are available; a connected compatible controller is still needed. Missing menu APIs disable only the affected capability, rather than the HUD core. Nine core SDK exports remain mandatory; menu drawing, keyboard/blocking and notifications are probed independently. Optional extensions are getPadState, blockGameKey, gameInView and getHookKey.

**Mouse isolation remains separate:** only the exact verified VODKA 0.6.3 NativeAim/raw-mouse backend is enabled. On VODKA 0.7.0, 0.7.1 or an unknown mouse backend, use the keyboard/controller menu. Its mouse pointer and click actions are disabled; physical mouse motion can still steer the game camera. No old runner addresses are reused. A failed runtime mouse acquisition also falls back to navigation rather than closing settings.

Input suppression relies on the SDK contract and the chained game-window input path, not a universal engine input API. Custom runners that bypass those paths are not certified. Original game-build, PE, code, UI-shape and foreground/context checks remain. Runner settings are never changed. No VISE integration.

## Installation

1. Exit the game completely.
2. Install the required VODKA and stock ViceHook versions using their instructions.
3. Extract KeepMyHUD.dll and KeepMyHUD.ini into VODKA's mods directory, beside ViceHook.dll.
4. Start the game. Ready messages show the current shortcuts; settings become available during suitable gameplay.

Keep one KeepMyHUD DLL only. Remove older KeepMyHUD-Probe DLLs. Do not hot-reload: hooks and module are retained until process exit.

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

Select options using navigation, or click when mouse control is available. Changes apply and save immediately. Activate a binding, then press a supported keyboard combination; Escape or controller B cancels. Reset defaults restores the shipped configuration. Startup and all five HUD options default ON; Debug defaults OFF. The session toggle does not rewrite the startup preference.

Mouse capture has a short acquisition and close-drain period. Held navigation keys/buttons remain suppressed until release; focus/context loss clears them. Supported D-pad/A/B input navigates rather than closing settings. Unsupported pad buttons, sticks or triggers return to game control by closing settings. This is not a full gamepad neutralization API. The world continues while settings are open. Original Parent/Hard-Hide priorities can still hide an element.

## INI configuration

KeepMyHUD.ini sits beside the DLL. External edits reload approximately once per second.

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

Hotkeys accept Ctrl/Shift/Alt plus one letter, digit, F1-F24, Space, Home, End, PageUp, PageDown or Delete, subject to reserved-key checks. Bindings must differ. Escape, Insert, Windows shortcuts and conflicting BetterMoneyTransfer ATM editing combinations are rejected. Invalid booleans are disabled; invalid bindings retain valid defaults, with a log warning.

## Uninstallation

Exit the game, remove KeepMyHUD.dll and optionally its INI/log. Keep ViceHook and BetterMoneyTransfer files.

## Troubleshooting and known limitations

- Read KeepMyHUD.log beside the DLL for initialization, unsupported versions, conflicts, save errors or unexpected closures.
- Unsupported mouse backend: the menu remains available through navigation when the SDK/input/context checks pass. Use the INI if the menu APIs or game-window path are unavailable. Do not copy private addresses to another runner.
- A conflicting window procedure or unavailable gameplay context can prevent settings opening.
- Save failures: check directory permissions and a possible stale KeepMyHUD.ini.tmp. Back up files before removing a stale temporary file with the game closed.
- ViceMenu defaults to F4 plus navigation keys; KeepMyHUD defaults to Ctrl+F7/Ctrl+F8. ViceMenu routes keys without distinguishing Ctrl/Alt, so avoid sharing its main keys even with modifiers. User-defined ViceMenu/Lua hotkeys can also conflict. blockGameInput/blockGameKey block the game, not another plugin's keyboard callback.
- ViceHook 0.9.1 can rebind its console/reload keys. Those presses do not reach plugin handlers. Keep distinct bindings in both mods; KeepMyHUD observes compatible getHookKey values for interruption handling, but its binding validator cannot discover all ViceMenu assignments. Do not open both menus together. No runner or plugin settings are changed automatically.
- Some runners also reserve main keys irrespective of modifiers (for example VODKA 0.7.1 handles F8 in its own window path). Avoid conflicting hotkeys; this update does not edit runner bindings.
- For support, set Debug=true, reproduce briefly, and supply full KeepMyHUD and ViceHook logs. Debug records aggregates/transitions, never continuous frame/packet logs. Counters cover debug-enabled intervals, not complete frame coverage. Return Debug to false afterward.
- FrameWarp was inactive in the latest confirmed capture samples. No additional active-FrameWarp testing or unverified input support is claimed.
- Single-player use. No game values, reveal timers, camera angles or runner settings are modified.

## Validation

Version 1.0.1 has passed its keyboard-menu practical acceptance. Logs confirm successful initialization with ViceHook 0.6.1 and 0.9.1, HUD/render/keyboard capabilities with mouse=false, a HUD OFF/ON cycle and safe focus-loss closure without unexpected runtime errors. All 34 automated tests passed. Controller navigation is implemented but has no additional practical verification. Version 1.0.0 remains the accepted original mouse reference. No new mouse backend, universal mouse-axis suppression or blanket runner guarantee is claimed.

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

Precompiled releases are available on the GitHub Releases page.


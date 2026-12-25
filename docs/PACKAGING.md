# Packaging and first-release procedure

## Current release state

The owner selected **private use on two Windows PCs and one Intel Mac**. No public release, upload, signing identity or notarization is authorized. The project license remains undecided. The two pinned 0.9.8 packages `openh264` and `openh264-sys2` have individual BSD-2-Clause exceptions in `deny.toml`. Re-review both on version changes. The general license allowlist is unchanged.

Run these commands from the same revision on each build host. Use the pinned Rust toolchain, Python 3.10 or newer, Cargo Deny, the Windows MSVC toolchain or native Xcode command-line tools. On a new machine run `cargo fetch --locked` before the offline notice check. Stop on any failed command. Run the full platform check script before accepting a private build. The existing advisory warning flags leave warnings to review manually. With an already populated cache the following checks can run offline on either build host.

```text
cargo deny --frozen --target x86_64-pc-windows-msvc check --warn vulnerability --warn unsound --warn unmaintained --warn notice --warn yanked
cargo deny --frozen --target x86_64-apple-darwin check --warn vulnerability --warn unsound --warn unmaintained --warn notice --warn yanked
```

The package builders check notices and release features. The checks above are separate release gates. An offline advisory check only reports the local database snapshot. Keep installation, permission prompts, service recovery, real streaming and the 24-hour soak **HUMAN-PENDING** until observed.

## Reproducible portable release

The workspace release binaries use the profile in the root Cargo manifest. Package archives are assembled in a stable path order with fixed ZIP timestamps; each archive has a basename-only, GNU-compatible `.sha256` sidecar. The Windows installer and macOS app ZIP/DMG also receive sidecars immediately after creation. The Rust toolchain and lockfile are pinned. Generated dependency notices are part of the archive.

Windows PC:

```powershell
python scripts/gen-notices.py --check
scripts/build-release.ps1 -DryRun
scripts/build-release.ps1
scripts/build-installer.ps1
```

macOS:

```sh
python3 scripts/gen-notices.py --check
bash scripts/build-release.sh --dry-run
bash scripts/build-release.sh
```

The Windows builder uses native x64 MSVC and `target/release`. The Mac builder explicitly targets `x86_64-apple-darwin` and Monterey 12.0. Both stage enumerated support files and reject a missing helper or wrong architecture. Mac executables and shell scripts are stored as mode 0755 in the ZIP. Developer-only bundle and notarization scripts remain in the checkout. The portable archive needs no build tools to run.

Artifacts go to ignored `dist/`. The portable archive contains the app, host-agent, support documentation, icon outputs and the platform's human-run setup scripts. ZIP timestamps are normalized to 1980-01-01 UTC; compression output can still differ across Python/zlib implementations or binary toolchains. Checksums identify the exact produced bytes; they are not a claim that all compiler builds are byte-for-byte reproducible. Sidecars contain `<lowercase SHA-256><two spaces><artifact basename>` followed by LF, so they are stable across the Windows and macOS packaging scripts and can be checked from `dist/` with `shasum -a 256 -c <sidecar>` on macOS. On Windows, compare the sidecar's first field with `(Get-FileHash <artifact> -Algorithm SHA256).Hash.ToLowerInvariant()`.

A release build and artifact sizes are recorded in the current session entry in `docs/PROGRESS.md`. Private idle memory and 24-hour resource use remain unmeasured; record them in `docs/HARDWARE.md` after observing the release processes. Do not infer idle memory from fake UI measurements.

The release profile uses measured thin LTO, one codegen unit, symbol stripping, and unwind panic behavior; see [ADR 0032](decisions/0032-release-profile.md) for the default-versus-candidate sizes and build times. Startup behavior and idle private memory remain unmeasured; the release build has not been run as a live app or host. The app now installs the settings module's panic hook during startup. The hook writes only a bounded source location and a redacted payload marker; panic payload text is never logged because it may contain private runtime data.

## Windows installer

Run the Windows commands above in a non-elevated shell. The installer builder detects Inno Setup 6 in Program Files, LocalAppData or PATH. Alternatively pass `-CompilerPath` pointing to ISCC.exe. It derives the version from Cargo and checks the complete stage against the binaries and checkout. Rebuild if files have changed. Building does not run the installer. The expected artifact is `dist/racc-connect-<version>-setup-windows-x64.exe`.

**Human install.** Quit the viewer via the tray before upgrading. Stop the existing service before replacing its files. Check the installer hash, then run it from Explorer. If setup reports a required firewall, registration or startup failure, review the service and named rules before retrying. External PowerShell changes may survive an install failure. The separate `setup-windows.ps1` bootstrap also provisions build tools and installs the package. It verifies the installer sidecar and leaves launching the viewer to the normal user from Start.

The installer installs both binaries beneath Program Files, adds a Start Menu shortcut, leaves app autostart off by default for the Settings toggle, calls the existing service registration script, adds scoped Windows Firewall rules, and schedules removal of those service and firewall rules on uninstall. The user-data directory remains outside Program Files and is not removed by default. `scripts/uninstall-service.ps1` and `scripts/firewall-rules-remove.ps1` can be reviewed independently.

Before release, **HUMAN-PENDING**: install Inno Setup, build the installer, inspect the command output, install and uninstall on a clean Windows 10 VM, observe SmartScreen and firewall prompts, verify SCM/helper startup, confirm Run-key behavior, verify only Tailscale ranges are allowed, and check cleanup. SCM service and helper source exists but has not been installed or run on either Windows PC; do not treat the installer source or portable ZIP as a verified host product.

Run firewall setup only from an elevated PowerShell session and only after reviewing the displayed paths:

```powershell
scripts/firewall-rules.ps1 --agent-path 'C:\Program Files\Racc Connect\racc-host-agent.exe' --app-path 'C:\Program Files\Racc Connect\racc-app.exe' --dry-run
# Human action after review, elevated:
scripts/firewall-rules.ps1 --agent-path 'C:\Program Files\Racc Connect\racc-host-agent.exe' --app-path 'C:\Program Files\Racc Connect\racc-app.exe'
```

This permits inbound TCP 47473 for the host-agent and inbound UDP for the viewer app, restricted to `100.64.0.0/10` and `fd7a:115c:a1e0::/48`. Removal script deletes only the two named rules. Neither script has been executed against Windows Defender Firewall.

The installer source calls the M6 PowerShell service registration and starts the service. SCM entry, service supervision, and helper-launch source are present, but have not been installed or run on either PC. Compilation alone cannot establish runtime service behavior.

## macOS app bundle and login agents

`scripts/build-macos-app.sh` must run on an Intel Mac with the pinned Rust toolchain and Xcode command-line tools. It creates `dist/Racc Connect.app`, embeds the app and host-agent, adds the app icon and third-party notices, writes `Info.plist` with Screen Recording and Accessibility explanations, chooses a normal Dock-visible app (`LSUIElement=false`), ad-hoc signs for local testing, and runs `codesign --verify` and `plutil -lint`. It also creates `dist/racc-connect-<version>-macos-x64-app.zip` with a `.sha256` sidecar.

The owner can run `bash scripts/build-macos-app.sh` on the Intel Mac. This builds the portable release first and then creates the local ad-hoc bundle. It does not install the bundle. The separate `bash setup-macos.sh` bootstrap stages and checks the signature before replacing the installed app. If a subsequent step fails, it attempts to restore the previous bundle and plists. Inspect the recovery directory printed on failure and confirm both LaunchAgent states. A successful launch request does not verify runtime health.

The script is **not run** on Windows. **HUMAN-PENDING on the 2015 Mac:** build the Intel bundle, inspect its contents, verify ad-hoc signing, launch it, grant Screen Recording and Accessibility, and check host/viewer runtime and thermal behavior. A per-user host LaunchAgent template/script and a private Unix-socket host IPC server/client are source-integrated, but neither was run on a Mac, so background login hosting is not verified.

`scripts/install-launch-agents.sh` supports installing both the app and host LaunchAgents, installing only the supervised host agent, and removing both; `scripts/uninstall-launch-agents.sh` removes both. The setup script installs only the host agent. App autostart is off by default and is toggled from Settings; the setting writes the `com.racc.connect` plist and applies the change to the current GUI login domain. The host agent invokes `racc-host-agent host` with KeepAlive enabled so launchd restarts it after failure. The foreground Mac host ignores optional stdin EOF so it can remain alive under launchd. `packaging/macos/com.racc.connect.host-agent.plist.in` records the host launch contract. Newer login-item APIs are not required because the target may be macOS 12. The scripts, template, and private Unix-socket IPC have not been run on a Mac. The source includes a fixed-message 1 MiB-capped host log; no LaunchAgent or logger was run on the Mac. No LaunchAgent was installed by the agent.

For sharing beyond the owner's personal devices, an ad-hoc signature is insufficient. The owner must use a Developer ID Application certificate, hardened runtime, timestamped signing, and a Keychain notary profile. `scripts/notarize-macos.sh` takes those values from the owner's environment, submits via `notarytool`, staples the result, and creates a DMG. It writes SHA-256 sidecars for both the notarization ZIP and final DMG. It was not run and contains no credentials.

macOS firewall prompts are controlled by the macOS Application Firewall and Tailscale's network extension. The owner should approve the signed app when prompted, verify the connection over Tailscale, and record which prompts appeared. There is no macOS script that weakens the firewall or exposes a listener on public interfaces.

## Signing and SmartScreen

Windows code signing is not attempted. An unsigned installer or executable may show SmartScreen's publisher warning; the owner should verify the downloaded archive checksum and expected publisher/source before choosing **Run anyway**. A public distribution should use a trusted code-signing certificate and stable signing identity. Self-signing does not establish publisher trust.

macOS ad-hoc signing is for local evaluation and is not notarization. Gatekeeper may warn or refuse to open it; right-click override behavior should only be used for an artifact the owner built and verified. Public distribution should use Developer ID signing with hardened runtime and notarization. The agent must never receive or handle those credentials.

## Tray, close and single instance

The app now uses `tray-icon` 0.24.2 (MIT OR Apache-2.0), with a native Windows/macOS icon and menu. The icon is created by the iced update callback after the event loop has started, as required by the tray library. Since iced does not expose the underlying winit event proxy, the app polls tray and menu event receivers on its 250 ms UI tick; actions therefore have up to one tick of dispatch delay. The menu provides Open Racc Connect, a checked Hosting preference, and Quit. Left-click restores and focuses the window. The tooltip shows only the app name and connection state. Windows switches between generated connected/disconnected color icons; macOS uses the generated monochrome template image. Quit exits the UI process only.

Close requests now hide the native window after tray initialization. The app obtains the raw window handle inside iced's UI-thread `window::run` callback and uses Win32 `ShowWindow` or AppKit `NSWindow::orderOut`; tray Open and second-instance requests show and focus the window. If the tray or native operation is unavailable, the app falls back to the taskbar or Dock. The app marks the viewer hidden before invoking the native operation, so the viewer pauses decoding and sends its visibility command while hosting remains in the separate agent.

Saved logical geometry is validated against Windows monitor work areas converted with each monitor's effective DPI or macOS visible frames before the first window opens. If OS enumeration fails, it clamps to a bounded 1280×800 origin fallback. Cross-target compilation and the pure geometry/menu tests pass, but platform runtime behavior remains **HUMAN-PENDING** on both machines. The app now sends hosting enable/disable requests through local IPC; the Windows and macOS handlers currently return `Unavailable` because a safe host lifecycle toggle is not wired, so hosting does not change from that request. Tray icon/menu/tooltip, close/show, single-instance activation, and multi-monitor restore need hardware observation before release.

Settings now load from the per-user JSON file, apply sidebar/quality/hosting defaults, persist preference changes and window geometry, and display sanitized recovery notices. Startup geometry validation uses the current OS work areas, with a bounded origin fallback if monitor enumeration fails. The About page embeds the generated dependency notices and project artwork attribution. The project license remains undecided; no `LICENSE` file is present.

## License notices and license selection

`THIRD_PARTY_LICENSES.md` is generated from the non-development dependency graph of both binaries with `scripts/gen-notices.py`. `--check` fails when a dependency has no recognized SPDX license expression or when `THIRD_PARTY_LICENSES.md` differs from the current resolved dependency graph or `docs/ASSETS.md` artwork provenance. The resolved package inventory and license texts found in the local Cargo source cache are included. See the two version-specific exceptions above.

The source has no chosen project license. `docs/LICENSE_OPTIONS.md` is comparison material, not legal advice. The Noto Emoji raccoon artwork was not used; `docs/ASSETS.md` records the original vector artwork and the blocked Noto verification path.

## First-release human checklist

1. Keep artifacts within the three approved computers. Do not publish with an implied license.
2. Run `scripts/check-all.ps1`, build Release, record app and agent binary sizes, and measure idle private memory.
3. Confirm Inno Setup 6 is available, validate the `.iss`, build the Windows installer, and inspect the signed/unsigned warning behavior.
4. Install and uninstall on a clean Windows VM; test service startup, firewall scope, app autostart, tray/close/quit semantics, settings migration, and data preservation.
5. On the Mac, build and verify the Intel app bundle, permission prompts, tray/Dock choice, LaunchAgents, sustained VideoToolbox behavior and thermals.
6. If sharing, obtain and use owner-managed signing credentials, verify SmartScreen/Gatekeeper behavior, and complete notarization on the Mac.
7. Verify upgrade preserves settings and the service allowlist, then observe Windows and Mac resource usage for 24 hours.
8. Review `docs/HARDWARE.md` and `blocked.md`; remove pending marks only after the corresponding observation is recorded.

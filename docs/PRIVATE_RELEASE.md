# Private release and acceptance

Use this build only on the two Windows 10 PCs and the Intel Mac. Keep local access to the host during validation. Start with a spare user session and non-sensitive content. Do not depend on remote access for recovery.

## Before installing

- [ ] Use the same revision on all three computers. Save the previous known-good installer or Mac bundle, configuration and approved peer list privately. Quit the app from its tray or menu bar before upgrading.
- [ ] Verify SHA-256 against the value recorded on the build computer. A sidecar detects mismatches but does not authenticate a publisher. Stop on any mismatch. No public signing or notarization is included.
- [ ] Install and sign in to Tailscale independently. Check the expected peers with `tailscale status`. No router port forwarding is needed.
- [ ] If building from source, follow [packaging](PACKAGING.md). Run the standard commands below from the repository. Keep the full logs locally. The ignored Windows clipboard test writes two strings and replaces your clipboard. Save any content first. The other ignored test measures release throughput. Run each explicitly when ready.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Run these separately on Windows when ready to replace the clipboard and measure throughput.

```text
cargo test -p racc-app windows_real_clipboard_round_trip_with_fake_remote -- --ignored
cargo test --release -p racc-net release_mode_reassembly_microbenchmark_reports_datagrams_per_second -- --ignored --nocapture
```

## Windows 10, on each PC

1. Compare `Get-FileHash -Algorithm SHA256 .\racc-connect-0.1.0-setup-windows-x64.exe` with the recorded hash. Test the installer in a clean VM first. Install with the expected elevation prompt. The portable ZIP alone does not register a service.
2. Open Racc Connect from Start as the normal desktop user. Verify `Get-Service RaccConnectHost` reports Running. Check the installed program paths and that the firewall rules cover Tailscale only. Look for RaccConnectHost events in Event Viewer under Windows Logs, Application. Check that an unrelated non-administrator cannot change hosting from another account.
3. Open Settings. Confirm the local agent responds. With hosting enabled, inspect `Get-NetTCPConnection -State Listen -LocalPort 47473`. Reject wildcard or LAN listeners. The installed agent attempts hosting by default for a new profile. Disable it for viewer-only use.
4. Run [Windows hosting checks](RELEASE_WINDOWS.md). Test actual lock, UAC, unlock, sign-out, logon, display sleep, mode change and fast switching. **Protected desktops are unavailable.** Reject a build if it sends new protected content, keeps accepting remote input during suspension or fails to recover safely. Use local controls for elevation.
5. Check DXGI first. On a machine where duplication is unsupported, confirm the Performance panel reports WGC. Check the system indicator, separate pointer and hotspot, scaling, monitor removal, resize and recovery. Permission denial must not trigger the fallback. Record WGC as untested if no suitable hardware exists.

## Intel Mac

1. Use the matching source archive on the Mac. Extract it and change into the project root. Record `sw_vers`, `uname -m` and `xcode-select -p`. The native build needs Apple Command Line Tools and the C++ compiler. Install Tailscale and confirm the local account is online.
2. Review [Mac release checks](RELEASE_MAC.md). Run `bash setup-macos.sh` as the logged-in user. The script can install build tools and builds a personal, ad-hoc signed bundle. Verify `codesign --verify --deep --strict "$HOME/Applications/Racc Connect.app"`. Confirm the host LaunchAgent restarts after login and the viewer respects its autostart choice.
3. Test denial, grant and revocation for Screen Recording and Accessibility separately. Check the settings links and relaunch when macOS requests it. Confirm ScreenCaptureKit on supported OS versions, compatibility fallback where applicable, VideoToolbox and a single visible pointer. Start at 720p30. Record temperature and dropped frames before trying 1080p30.

## Cross-machine acceptance

Repeat with each machine hosting and each of the other two viewing. Fill in [HARDWARE.md](HARDWARE.md) with the device pair, revision, OS build, hardware, Tailscale path, duration, measured values and outcome. Never include private clipboard text or credentials.

- [ ] An unknown peer is rejected until approved locally. Reject, approve, reconnect and remove it. Confirm identity lookup failure denies access. Test direct and DERP paths where available.
- [ ] Disable hosting during a session. Verify the listener closes, remote input releases and video and clipboard stop. Confirm local settings still work. Restart the host and verify it stays off. Try enabling without Tailscale, check the failure, reconnect Tailscale and enable explicitly. Repeat ten times.
- [ ] Test every display, negative origins, different DPI, portrait, rapid switching and unplugging a selected display. Verify held frames, fresh keyframes, no stale input and no stuck keys. Check international layouts, relative motion, scroll, pointer edges and Escape.
- [ ] Try each quality tier, disconnect, reconnect and packet loss. Inspect all ten metrics, plot ranges, event history and missing samples. Measure actual LAN latency at 720p30 and switch time against the 100 ms and 150 ms targets. Record physical evidence separately from app timing.
- [ ] Check text clipboard opt-in, Unicode, duplicates, the 512 KiB limit, disabled and disconnected behavior and no private text in logs. Confirm the viewer releases capture and stops decoding while minimized or hidden. Restore and verify a new keyframe.
- [ ] Verify the integrated title bar, tray, resizing, focus traversal, saved settings, startup and single-instance restore. Complete a 24-hour soak with sleep, wake, idle and active periods. Record resource growth, crashes and recovery. Compare host private memory to the 20 MB idle and 60 MB active targets.
- [ ] Test upgrade, uninstall and rollback on a disposable installation. Confirm the expected service, firewall rules, login entries and shortcuts are removed. Preserve user data unless deliberately removing it.

## If anything fails

Turn hosting off. If the UI cannot confirm shutdown, stop the service locally with elevated `Stop-Service RaccConnectHost` on Windows, or run `bash scripts/uninstall-launch-agents.sh` from the source root on the Mac. Verify the listener is gone before continuing. Keep the failing build hash and sanitized log. Uninstall the Windows build through Apps & features and reinstall the saved version. On the Mac restore the saved bundle and previous LaunchAgents, then recheck permissions. Recheck host status, approved peers and disabled preferences before reconnecting. Keep the new build out of daily use until the failed step passes.

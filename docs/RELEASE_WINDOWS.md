# Windows hosting control and release checks

## How hosting changes

The Windows helper keeps its named pipe and allowlist open independently of the Tailscale listener. A second helper cannot claim an existing pipe. The same lifecycle runs in console mode and under the existing Windows service. The service account, desktop privileges and helper launch token are unchanged.

The interactive user's profile owns the setting. The helper looks beside the allowlist for `%APPDATA%\RaccConnect\hosting.disabled`, falling back to `%LOCALAPPDATA%` when APPDATA is unset. Existing profiles without the marker retain automatic listening when the user starts the console host or the installed helper starts. Different Windows accounts have separate preferences and allowlists. Stopping a helper or closing the viewer does not edit this setting.

- **Turn off** creates the marker first. The owner blocks input, retires the runtime, releases clipboard, cursor, input, video, capture and encoder resources, and stops and drains the TCP server. Status, allowlist management and pending subscriptions remain available.
- **Turn on** checks the current Tailscale identity and address and enumerates displays again. A fresh runtime rejects handshakes until binding succeeds and the owner commits the setting. Each listener has its own event queue, so old events cannot activate a replacement session.
- **Failure** returns an unavailable response instead of optimistic success. A malformed preference path fails closed. If persistence fails while disabling, the current host still stops. Verify disk access before restarting because the preference may not have been saved. If a command times out, refresh status before retrying. An in-progress shutdown can finish after a timeout.
- **Startup recovery** retries failed automatic startup every 15 seconds while the profile allows hosting. An explicit enable that fails leaves the management pipe available for manual retry. A profile disabled before shutdown stays disabled after startup.

## Automated verification

Run from the workspace root on Windows.

```powershell
cargo test -p racc-host-agent
cargo clippy -p racc-host-agent --all-targets -- -D warnings
```

The focused `named_pipe_owner_rebinds_loopback_and_rejects_a_busy_port` test creates a private test pipe name and uses the test-only loopback listener. It exercises a port conflict, status and allowlist queries, a stalled TCP peer, shutdown, persistence and same-port rebind. No production listener or desktop session is needed.

## Human acceptance

Use a non-sensitive desktop on both Windows machines and keep physical access. Repeat once per account used for hosting. Record the revision, OS build, GPU driver and outcome for each run in [HARDWARE.md](HARDWARE.md). Service, GPU, Tailscale and remote input behavior remain **HUMAN-PENDING**.

- [ ] Start a single host helper with Tailscale online. Confirm that the app can manage it. Verify the TCP listener uses a local Tailscale address only. Inspect with `Get-NetTCPConnection -State Listen -LocalPort 47473`.
- [ ] While an approved viewer is connected, disable hosting. Verify input release in a scratch window, no new clipboard changes, no remote video packets, no listener and zero viewers. Confirm that local status and approvals remain accessible.
- [ ] Restart the helper, then sign out and back in as the same user. Verify hosting stays off. Re-enable and reconnect. Confirm the first picture is current, previous input is released, and clipboard sync requires the intended session preference.
- [ ] Disable hosting, disconnect Tailscale and try enabling. Verify a clear failure and no listener. Reconnect Tailscale, retry and verify a single listener. Repeat after a Tailscale address change.
- [ ] Repeat three cycles while the viewer is reconnecting. Confirm that stale session events never change the new session and that an unapproved peer cannot stream.
- [ ] Follow the service, lock, UAC and fast-user-switch checks in [HARDWARE.md](HARDWARE.md). The existing interactive desktop restriction still applies.

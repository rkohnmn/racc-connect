# Intel Mac host release checks

The launch agent and the remote listener have separate lifetimes. Starting the host continues to enable sharing by default unless a user has disabled it. A disabled host still accepts management requests on the private per-user socket. The UI cannot start a missing agent through that socket.

## Hosting behavior

The owner thread applies the requested state before returning success. Its request queue holds one waiting command. Commands still queued after five seconds expire. An IPC worker waits up to 15 seconds for completion. A timeout or failure returns Unavailable. Refresh status to learn the actual state after an uncertain outcome.

- **Off** creates an empty mode 0600 marker at `~/Library/Application Support/RaccConnect/hosting.disabled` within the private application directory. It stops input, ends clipboard synchronization, closes video and cursor senders, drops capture and encoding, stops the runtime and joins the listener and remote handlers. If saving the marker fails the owner still stops sharing and reports failure. A restart may then use the previous preference. Correct the storage problem and disable again before restarting.
- **On** resolves the current online Tailscale node and bind address, enumerates displays, creates a fresh runtime, input worker and event queue, and binds a new listener. An unsuccessful attempt from disabled state keeps the marker. A malformed marker blocks startup. The allowlist and same-user management socket remain in place across toggles. Every new peer must pass the usual identity and approval checks.
- An already enabled host retries a failed startup or runtime failure after 15 seconds. An explicit failed enable request does not schedule a later retry. Permission state is separate from listener readiness. Missing permissions can prevent remote capture or input on an otherwise listening host.

## Evidence from Windows

[TESTED-FAKE] On 2026-12-25 the standalone owner tests passed on Windows, including a loopback TCP peer disconnect and same-port rebind, disabled restart, failed rebind, failed stop, invalid preference and management acknowledgment. The Windows host-agent suite also passed. These tests do not exercise macOS APIs.

[UNVERIFIED] The production Intel Mac build remains unverified. On Windows the ordinary Apple-target host check stopped in `openh264-sys2` because the Apple-target C++ compiler was missing. A separate, disposable metadata-only copy of the workspace checked the host's Rust code and tests with strict Clippy. The copy used the crate's original Rust bindings without running the native OpenH264 build script. No production dependency or build gate was changed. This diagnostic cannot prove native compilation, linking or runtime behavior.

## Native verification

[HUMAN-PENDING] On the 2015 Intel Mac, use the same revision on the viewer and host. Record model, OS, toolchain and results in [HARDWARE.md](HARDWARE.md). Do not run two host processes in the same account.

```sh
sw_vers
rustc --version
xcode-select -p
cargo check --locked --workspace --target x86_64-apple-darwin
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release -p racc-app -p racc-host-agent
```

Use non-sensitive content and keep local access to both computers.

- [ ] With the agent running, verify that the socket and directory belong to the logged-in user, with modes 0600 and 0700. Confirm the local app can read status and approvals even with Tailscale offline.
- [ ] Verify `lsof -nP -iTCP:47473 -sTCP:LISTEN` shows only the Tailscale listener when enabled and no listener for this process after disabling. Check that an unapproved viewer is rejected and a pending request appears locally.
- [ ] Connect an approved peer at 720p30. Disable while viewing and verify the viewer disconnects, injected keys and buttons release, video and clipboard stop, and no stale peer events reach the next session.
- [ ] Restart the agent while disabled and confirm the listener stays closed, pending and approved peers remain accessible, and the UI reports disabled. Enable again and verify the same port accepts only an approved peer.
- [ ] While disabled, disconnect Tailscale and attempt to enable. Verify that the UI reports failure, the marker remains and restoring the network alone does not enable hosting. Re-enable manually. Repeat the toggle at least ten times and inspect process memory, threads, sockets and responsiveness.
- [ ] Verify Screen Recording and Accessibility permission reporting, the 720p30 thermal and latency checks, and the other Mac release items in [HARDWARE.md](HARDWARE.md). Signing and notarization remain separate manual steps.

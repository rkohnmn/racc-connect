# M4b UI shell

This document describes the native desktop shell in crates/app, its metadata boundary with racc-core, and current verification limits. The implementation uses iced 0.14.0 with its native wgpu renderer. The app has both a deterministic fake-data mode and a discovery-first live viewer path; the live path is source-integrated but still needs cross-machine hardware verification.

[View the Windows demo at 1280 × 800](ui-session-demo.png)

## Layout and interaction

The app has four regions:

| Region | Width | Contents |
|---|---:|---|
| Device rail | 72 logical px | Home, online/offline device entries, discovery entry, and Session navigation |
| Device sidebar | 264 px open / 48 px collapsed | Selected peer, display list, control and system actions, and local session controls (compact icon rail when collapsed) |
| Session workspace | Flexible, at least 360 px | Strong session header and status, display strip, framed letterboxed wgpu surface, and a persistent compact control dock |
| Telemetry sidebar | 300 px open / 48 px collapsed | Session and host stats, recent event log, and collapse control |

The default window is 1280 × 800 logical pixels with a 1050 × 640 minimum. The restored size depends on the saved geometry and available work area. Layout tokens live in `crates/app/src/design.rs`. The sidebars collapse independently, and the session toolbar adapts to the remaining space. Home lists computers and connection readiness. Settings includes host access, default quality and local preferences. Keyboard and pointer capture have independent controls. Audio stays disabled.

### Window controls

The 32 px title bar shares the device rail background. On Windows, drag the caption to move the window or double-click it to toggle maximization. The three buttons minimize, maximize or restore, and hide to the tray. If tray initialization fails, hiding minimizes to the taskbar. Resize from the edges and corners. Fullscreen hides the caption and sidebars. On macOS the transparent title bar preserves the system window controls.

### Performance history

Open Performance and choose Stream, Network, Host or Events. The plots cover frame rate, receive and upload rates, round trip, smoothed RTT, jitter, packet and frame loss, host CPU and app CPU. Choose a 15, 30 or 60 second window and hover to inspect a sample. Each chart includes units, a scale and summary statistics. Missing samples break the line. The app retains at most 241 snapshots from the last minute at approximately four samples per second. Disconnecting or changing peers clears history. The charts contain metadata only.

Action buttons use quiet unselected rows, visible hover and pressed fills, accent borders for selected items, and a focus ring. The device rail uses name initials and online dots rather than branded artwork. Offline or non-host-capable devices cannot be selected for streaming. Other overlays cover connecting, switching, paused, reconnecting, approval, and error states.

| Interaction | Result |
|---|---|
| Home | Opens the fake device overview. |
| Online host in device rail | Selects the host and opens its selected display in the session. |
| Home Connect | Sends Connect with the selected default quality; offline or unapproved hosts are disabled. |
| Offline or unapproved peer | Shows its state; the rail entry is disabled for streaming. |
| Discover | Requests a fake device rescan and re-emits known peer status. |
| Header monitor selector or sidebar display row | Sends SelectDisplay for an available display. The old frame remains through the 150 ms simulated switch and until matching reset/readiness metadata is polled. |
| Remote Desktop | Toggles keyboard and mouse capture together. |
| Keyboard or mouse capture controls | Toggle the two local capture states independently. Actual event forwarding is not part of M4b. |
| Session quality | Sets the active session preference; the fake host can clamp it to the display and platform tier. |
| Settings default quality | Sets the preference used when selecting a future peer. |
| Sidebar controls | Collapse or expand the device or telemetry sidebar. |
| Fullscreen and Hide | Fullscreen expands the session. Close hides to the tray and pauses the viewer. Escape releases both capture states. |
| Audio | Disabled; tooltip reads “not supported.” |

The keyboard map currently implemented is:

| Key | Behavior |
|---|---|
| Tab | Move focus to the next enabled action button |
| Shift+Tab | Move focus to the previous enabled action button |
| Enter or Space | Activate the focused action button |
| Escape | Release keyboard and mouse capture |

The custom focus wrapper adds focus traversal, activation, and a visible accent ring. Explicit accessible-name/role metadata is not assigned to controls in the current app. The visual text and tooltips are not a substitute for screen-reader labels. The availability and completeness of iced 0.14 accessibility APIs have not been established in this milestone.

## View model, core bus, and video handoff

crates/app/src/view_model.rs is the toolkit-independent reducer. ViewModel::reduce_action changes local UI state and returns racc_core::UiCommands; ViewModel::apply_event applies metadata CoreEvents from the core. Widgets render the resulting state and translate interactions into UserActions. The app polls events and a CoreSnapshot on its 250 ms telemetry timer.

CoreHandle, UiCommand, CoreEvent, and CoreSnapshot carry commands and metadata only. The core crate contains no iced types. Video pixels and frame metadata do not travel through the UI event bus: the renderer reads the latest frame directly from the separate FrameSource handoff. A producer publishes through FrameSink, replacing stale frames instead of growing a queue. Fake mode draws a synthetic landscape in iced's native wgpu context. The live viewer publishes bounded NV12 planes through the same separate handoff; the shader uploads Y and UV planes to persistent textures and converts limited-range BT.709 to RGB. Live color and hardware pacing have not been visually verified.

The four shell regions use iced's `lazy` widget with independent cache keys. A telemetry-only change rebuilds the telemetry sidebar content; the device rail and device sidebar keys remain stable. The workspace key includes the live RTT shown in its subtitle, so a changed RTT rebuilds that region. A unit test verifies these dependency boundaries. Iced still calls the root view, lays out the window, and redraws the full window after an update; this cache avoids rebuilding and diffing every child subtree, not full-window rendering work.

## Fake scenario

Normal launch uses the discovery-first live viewer path. Run with --fake to use the deterministic racc-testkit::FakeCore scenario. It contains three peers: an online Windows host with three displays, an offline Windows peer, and an online Mac peer that is initially not host-capable. The fake Mac peer can produce the authorization prompt and becomes host-capable after approval.

The fake Windows host starts with a synthetic landscape rendered by the native shader at a target of 30 fps. The demo varies telemetry over time and includes scripted events. A simulated switch holds the previous frame for 150 ms and waits for matching reset and decoder readiness before replacement.

## Running and measurement controls

    cargo run -p racc-app
    cargo run -p racc-app -- --fake
    cargo run -p racc-app -- --fake --telemetry-collapsed
    cargo run -p racc-app -- --fake --measure-secs=60
    cargo run -p racc-app -- --fake --telemetry-collapsed --measure-secs=60
    cargo run -p racc-app -- --fake --fake-idle --measure-secs=15

--measure-secs=N prints interval statistics and exits after the measurement duration. --telemetry-collapsed starts with that sidebar collapsed. --fake-idle disables synthetic frame advancement and frame sampling while leaving the app window and telemetry updates active; it is a measurement path, not the normal session view.

Fake mode samples when the observed latest FrameSource frame ID changes, timestamps observations with a CPU monotonic clock, and computes median, p95, and count above 40 ms. This is a source-update cadence proxy: it does not measure GPU completion, monitor refresh, or physical presentation. The Release app was run visibly on Windows 10.0.19045 with a five-second process warm-up. Process CPU used the `TotalProcessorTime` delta divided by sampled wall time; private bytes were sampled about once per second. Frame cadence uses the app's own 60-second `--measure-secs` window.

### Release measurements

| Mode | Frame window | Frame-ID cadence samples | Median | p95 | >40 ms | Mean CPU (CPU-s/s) | Private memory mean / peak |
|---|---:|---:|---:|---:|---:|---:|---:|
| Sidebar open | 60 s | 1,683 | 33.23 ms | 34.97 ms | 16 | 0.065 | 307.0 / 307.1 MiB |
| Telemetry collapsed | 60 s | 1,683 | 33.28 ms | 34.70 ms | 15 | 0.044 | 304.0 / 304.9 MiB |
| Fake idle | 15 s | no frame samples | n/a | n/a | 0 | 0.063 | 305.5 / 305.7 MiB |

For this post-cache release rerun, app cadence used the stated 60-second frame window. A five-second process warm-up preceded external process sampling; open, collapsed, and idle CPU/private-memory windows were 59.12 s, 57.97 s, and 11.18 s, with private bytes sampled about once per second. Each run exited with status 0 and wrote the cadence summary. Measurements describe this Windows machine and this Release build only. They do not measure GPU usage, physical presents, or the 2015 Mac. The owner asked us to proceed without waiting for screen access. The visual review is deferred to blocked.md and remains HUMAN-PENDING; it no longer halts coding.
### Comparison with M4a

M4a's owner-observed iced run generated 1,884 synthetic frames at 33.334 ms mean and 34.289 ms p95. It uploaded 1,464 latest frames; active upload intervals averaged 33.469 ms, p95 35.453 ms, and maxed at 159.509 ms. The owner reported no visible stutter in that 60-second run. M4a's earlier run recorded 1,685 uploads over 61.868 seconds, with active intervals averaging 33.372 ms and p95 37.420 ms.

M4b's post-cache open-sidebar p95 is 34.97 ms and its >40 ms count is 16 in 60 seconds. M4a recorded a 35.453 ms p95 active upload interval and a 159.509 ms maximum. These are different measurements, not a direct before/after comparison; neither measures physical monitor presents. The human M4b visual review remains HUMAN-PENDING in `blocked.md`; coding continues under the owner's explicit instruction.

## Known limitations

- Normal launch starts Tailscale discovery and the live viewer adapter; `--fake` retains the deterministic test scenario. The live path is source-integrated but has not completed a remote host session on hardware.
- The Windows live viewer uses the Media Foundation decoder factory and the macOS app build selects VideoToolbox. The Windows decoder currently returns CPU NV12 planes; hardware DXVA texture interop is not implemented. The renderer uploads the planes to wgpu, and real decode, capture, color and presentation remain unverified.
- Input capture/release and host injection have bounded source paths and fake tests, but two-PC interaction and pointer accuracy remain HUMAN-PENDING. Peer approval UI and Windows/macOS app-to-host IPC are source-integrated; the Windows helper currently returns Unavailable for hosting enable/disable, and neither IPC runtime has been exercised on its target OS.
- Text clipboard read/write is source-integrated on the Windows and macOS viewer/host paths and gated by the active-session opt-in. Real peer-to-peer transfers and macOS runtime behavior remain HUMAN-PENDING.
- Native tray menus, close-to-tray/restore, second-instance activation, settings persistence, and autostart controls are source-integrated. Their platform runtime and autostart behavior remain HUMAN-PENDING. Hosting control remains unavailable in the Windows helper.
- The Release measurements above are frame-source update and process-resource proxies, not physical present or GPU completion measurements.
- The custom controls support keyboard focus traversal and visible focus indication, but explicit screen-reader names/roles are absent and iced 0.14's accessible-name coverage has not been audited.




## Visual hierarchy refresh — 2026-10-07

The session page leads with a named remote session and live state, keeps display choices in a compact strip, frames the native wgpu surface in a near-black canvas, and anchors quality and capture actions in a bottom dock. Telemetry groups connection metrics, host details, and recent events. Home device cards emphasize readiness and display count; the left rail and local-session panel use a consistent, original glyph treatment. The attached image informed information hierarchy and spacing only; its logo, illustrations, names, and assets were not copied.

The token palette now has a deliberate depth order: graphite rail, dark workspace, lighter device/telemetry sidebars, raised surfaces, cards, hover fill, and a separate selected fill. The blue-purple accent has distinct foreground and active-fill roles so section labels, focus indicators, and pressed buttons stay legible. Nested panel borders are quieter so surface fills establish hierarchy without outlining every card equally. Status colors remain separate for ready, offline, and destructive actions. A design-token test verifies at least 7:1 contrast for primary, muted, and accent text across the main/sidebar/surface/card backgrounds and 4.5:1 for active and destructive button fills.

Session badges derive from connection and stream metadata; the subtitle reports RTT as unavailable when no measurement exists. Owner review remains pending in [the hardware checklist](HARDWARE.md#m4b--fake-ui-visual-review).

# Open Questions

Record unresolved product, architecture, environment, or instruction questions here. Resolve them with the project author before making assumptions that affect implementation.

1. [RESOLVED] The project name is Racc Connect.
2. [RESOLVED] Private use on three machines. No public project license selected.
3. Which Tailscale LocalAPI access method must the identity crate use on each supported platform and installation flavor?
4. [RESOLVED — M4a] Iced 0.14.0 selected for its same-pass wgpu shader path, MIT license, and measured Windows spike results; owner watched the final run and reported no visible stutter. Full evidence is in ADR 0001.
5. [RESOLVED] Documentation may mention Discord only to describe design inspiration. Product code, identifiers, UI strings, window titles, branding, package or file names, and shipped assets must not use its name, logo, or assets.
6. [RESOLVED] The verification scripts are listed in AGENTS.md as required by section 10.3.
7. [RESOLVED] docs/DEV_SETUP.md and both check-all scripts use `cargo deny check --warn vulnerability --warn unsound --warn unmaintained --warn notice --warn yanked`.
8. [RESOLVED — M10 ASSET FALLBACK] The exact Noto Emoji asset/version/license was not verified, so the shipped logo uses original in-repository SVG artwork instead. No Apple emoji or other product logo is used. Replacing it with Noto requires the source/license verification recorded in `docs/ASSETS.md`.
9. [OWNER CONFIRMATION] Confirm the Mac's exact model and year in About This Mac. Its supplied specifications are consistent with a mid-2015 15-inch MacBook Pro, but that identification is an unverified inference.
10. Which Unicode text-injection behavior is needed for international keyboard layouts?
11. After M7 measures input latency and loss, should mouse motion move from the reliable TCP control channel to latest-wins UDP?
12. After observing real encoder output, what maximum protocol frame-size policy is required?
13. [RESOLVED — M2] Uniform fragment sizing is enforced: non-final payloads are exactly 1182 bytes and the final payload is 1–1182 bytes. UDP datagrams preserve boundaries and WireGuard authenticates them, so in-transit payload truncation is outside the threat model. A shortened final payload cannot be distinguished from a valid shorter final fragment because v0 carries no full-frame byte length.
14. [RESOLVED — project v0 scope] M2.5 recommended measuring selective NACK and FEC, but AGENTS.md and docs/PROJECT_SCOPE.md explicitly exclude both from v0. M3b and later v0 milestones keep incomplete-frame drops plus the existing rate-limited `RequestKeyframe` recovery. Revisit only if the owner explicitly changes the fixed scope.
15. [HUMAN-PENDING — M2] How does `std::thread::sleep` pace the 233 KB frame on the 2015 Intel Mac? Windows 10 PC #1 measured 20,167 µs versus the 19,999 µs target; Mac timer behavior is not measured.
16. [HUMAN-PENDING — M7] Once Tailscale is installed and confirmed on both Windows PCs, what do two-machine loss, direct/DERP path, and end-to-end frame recovery measurements show? This machine had no Tailscale installation, so M2 tested loopback only.

17. [RESOLVED — project v0 scope] The M2.5 NACK/FEC wire follow-up is out of scope. M7 remains on the existing rate-limited `RequestKeyframe` path; no retransmission or parity wire format is added unless the owner explicitly changes scope.
18. [RESOLVED — M2.5 LOOPBACK CHECK; HISTORICAL LOSS STAGE INCONCLUSIVE] The original real-UDP smoke test failed three times with one fewer receiver datagram than the proxy's old `forwarded` counter reported, despite zero configured proxy loss. It also required zero keyframe requests after that loss, which contradicted the expected UDP loss-recovery path. The test now asserts exact delivery when no loss is observed and otherwise requires a keyframe request and recovery at the trailing IDR. The proxy now distinguishes successful sends from failed/short `send_to` calls. The corrected test passed in the final full workspace and both `check-all` runs. Historical send-versus-receive loss stage remains unknown; no protocol or transport-wire issue was found.
Final evidence: offline `cargo test --workspace` passed with racc-net 32 passed/1 ignored, racc-proto 20 passed, racc-testkit 15 passed, and all other unit/doc harnesses at 0 tests. Both offline `scripts/check-all.ps1` and `scripts/check-all.sh` completed successfully. The separate `PROPTEST_CASES=10000` racc-net run and both platform compile-only checks also passed. After the user explicitly authorized the exception, the required normal push completed successfully as a non-forced fast-forward from `d32a27d` to `c49b04b`; the final acceptance-status report was then published by another normal fast-forward.

19. [M3a ADR NUMBERING CONFLICT] ADR 0015 already records the accepted M2.5 testkit unconstrained-link decision. M3a's requested topology ADR is saved as 0016, coordinate ADR as 0017, and telemetry ADR as 0018 so the accepted record is not overwritten. Confirm whether the history should later be renumbered.
20. [M3a WIRE GAP — DECODER TELEMETRY] Current racc-proto StatsReport contains capture backend and encoder, but no decoder code or field. M3a leaves decoder Unknown and uses a local reserved decoder-code mapping. Decide in a later protocol/API milestone whether to add a decoder kind to StatsReport; do not silently change the v0 wire format.
21. [M7 TELEMETRY FOLLOW-UP — M2.5] The transport audit's hybrid recommendation may need bounded counters for NACK rounds/retransmits, parity recovery, parity bytes/overhead, and stale/recovery results if M7 selects it. M3a telemetry types do not preempt that decision or implement the mechanism.

22. [RESOLVED — M3b scope] The supplied M3a objective ends mid-sentence in its M3b handoff paragraph. M3b implemented the host and viewer session lifecycle scope explicitly stated in AGENTS.md; no additional requirements were inferred from the missing text.
23. [RESOLVED — USER AUTHORIZED NORMAL PUSH] Automatic approval review initially rejected a direct push to shared/default `main` because explicit authorization to publish these M3a commits was missing from the trusted transcript. The user then explicitly authorized a normal, non-forced push. The M3a commits were successfully published as a fast-forward from `c144d11` to `cb606f6`; the initial rejection is retained here for audit history.
24. [RESOLVED — OWNER DECISION / M3b OVERRIDE] M3b's prompt defaulted the host orphan timeout to 10 seconds. The owner selected 5 seconds; `HOST_ORPHAN_TIMEOUT_US` and `DEFAULT_CONTROL_DISCONNECT_TIMEOUT_US` are 5,000,000 microseconds, and host streaming stops at that boundary.

25. [RESOLVED — M4b instructions] The supplied docs/goals/M4b.md launcher references docs/goals/COMMON.md, but that shared file is absent from this checkout. The owner authorized proceeding with AGENTS.md and the prompt's explicit acceptance checks as the shared requirements.

26. [IMPLEMENTED, HUMAN-PENDING] WGC is an interactive-only fallback for unsupported desktop duplication. Verify real GPU behavior using the release guide.
27. [M5a] The EDID registry reader is implemented, but the PC #1 metadata probe used connector-path identity for all outputs. Confirm whether connector-only fallback is acceptable when EDID serial data is unavailable, or whether those displays should be marked unstable/unavailable.
28. [M6] The current helper design targets `WinSta0\Default`; it does not attach to the Winlogon secure desktop. The host must report secure-desktop capture as unavailable unless a separately reviewed implementation is proven.
29. [M7] Pointer injection currently has virtual-desktop absolute mapping foundations. The prompt requires measuring that against `SetCursorPos` on each monitor and selecting a default; that measurement and alternative backend are not available without an owner-run interactive test.
30. [RESOLVED — M8 WIRE] Protocol v5 ClipboardUpdate includes origin and a versioned u64 logical clock; golden-vector and malformed-input coverage are recorded with the protocol changes.
31. [M9] The Mac model and macOS 12.7.6 are owner-reported. Confirm the exact model/year and live OS version before treating ScreenCaptureKit availability or VideoToolbox performance as known.
32. [RESOLVED] Private use only on the two Windows PCs and Intel Mac. No publication, signing identity or notarization authorized.

33. [RESOLVED — M6 BEST-JUDGMENT IMPLEMENTATION] A peer IP may make at most 20 accepted TCP connection attempts in each fixed 60-second window. The bounded table retains at most 4,096 peer IPs and fails closed when full. The limit runs before worker creation and whois, includes clients that never send Hello, and is covered by tests. This accommodates the viewer's 5-second reconnect backoff while bounding repeated connection and identity work.
34. [RESOLVED — M8 PROTOCOL v5] Added `ClipboardSyncControl { enabled }`. ViewerRuntime sends it after a successful handshake and on user toggles; the authenticated host starts or ends its clipboard policy session from this signal. Golden-vector, malformed-value, runtime-loopback, and host forwarding tests cover the control.
35. [RESOLVED] The owner authorized BSD-2-Clause only for the pinned openh264 and openh264-sys2 packages at 0.9.8. Review before upgrading.
36. [RESOLVED — OWNER AUTHORIZATION, 2026-10-07] The owner explicitly authorized enabled-session Windows text sync: read local clipboard text up to 512 KiB, send it only to the selected Tailscale peer, and apply received text locally. The implementation starts disabled and enforces the session toggle. Images and files remain out of scope.


37. [RESOLVED — M9 PROMPT / ADR 0042] macOS captures the pointer in video and sends hidden cursor metadata so the viewer does not draw a duplicate. This is scoped to M9 macOS capture; Windows continues to use separate cursor metadata. Verify both Mac capture paths on Monterey.

38. [RESOLVED — M8 PROTOCOL v5] StatsReport now reports optional host-process CPU usage, and HostEventReport carries bounded lifecycle kinds for capture loss/recovery, encoder fallback, pause, and resume. Both are covered by v5 golden/robustness and fake-loopback tests; hardware observations remain HUMAN-PENDING.

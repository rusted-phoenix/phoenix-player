# librqbit-dualstack-sockets 0.7.0, patched for Phoenix Player

Upstream: crates.io `librqbit-dualstack-sockets` 0.7.0 (Apache-2.0), the socket helpers of
librqbit 9 (used by librqbit and librqbit-utp). Used through `[patch.crates-io]`. Every
change is marked `PHOENIX PATCH` in the source.

Problem: `BindDevice::bind_sref` in `src/bind_device.rs` picks its code by
`target_os = "macos"`, and every other non-Windows system gets the Linux variant, which
calls `socket2::Socket::bind_device`. socket2 has no such method on iOS, so the crate did not
compile for `aarch64-apple-ios` (error E0599) and the iOS app build failed in its Rust step.

Change: the macOS variant (`bind_device_by_index_v4`/`_v6`, `IP_BOUND_IF`) is used on every
Apple system (`target_vendor = "apple"`); socket2 offers those calls on iOS, tvOS, visionOS
and watchOS too.

Test: `tools/check.ps1` type-checks this crate for `aarch64-apple-ios` (pure Rust, works on
Windows); it fails without the patch. By hand:
`cargo check -p librqbit-dualstack-sockets --target aarch64-apple-ios`.

Drop this patch when upstream releases a version that compiles for iOS.

Also: `BindDevice::new_from_name` on Windows names its unused argument `_name`, so Windows
builds no longer warn about it.

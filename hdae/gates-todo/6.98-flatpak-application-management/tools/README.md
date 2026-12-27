# Checkpoint A probes

Design/dependency tools only; neither is part of the production build. Run on Rocky
Linux ARM64 with the current repository checkout. Lockfiles pin the tested inputs.

## Flatpak API

Requires Rust, pkg-config, Flatpak/OSTree development headers and runtime libraries.

```sh
cargo run --locked --manifest-path hdae/gates-todo/6.98-flatpak-application-management/tools/api-probe/Cargo.toml -- /tmp/outpost-flatpak-empty-installation
```

Use a new temporary path. The probe constructs a user installation and an empty
transaction, asserts zero operations and exits. It does not run a transaction.
Expected output: `libflatpak Rust API: temporary installation and empty transaction constructed; no transaction run`.

On the retained VM, development packages were downloaded with `dnf download --resolve
flatpak-devel ostree-devel` and extracted with rpm2cpio/cpio beneath
`/tmp/outpost-flatpak-a/headers`; no RPM was installed. Extracted pkg-config prefixes
were redirected to that directory. Development libflatpak.so/libostree-1.so symlinks
pointed to the already-installed versioned runtime libraries in /usr/lib64.
PKG_CONFIG_PATH selected the extracted lib64/pkgconfig directory. A fresh disposable
build VM can install the normal development packages instead.

## Native GTK mockup

Requires GTK4 development files, Rust, and Weston for headless capture.

```sh
cargo build --locked --manifest-path hdae/gates-todo/6.98-flatpak-application-management/tools/native-mockup/Cargo.toml
hdae/gates-todo/6.98-flatpak-application-management/tools/capture-mockup.sh \
  "$PWD/hdae/gates-todo/6.98-flatpak-application-management/tools/native-mockup/target/debug/outpost-applications-mockup" \
  /tmp/outpost-applications-captures
```

Run the executable without OUTPOST_MOCKUP_CAPTURE on a Wayland desktop to navigate
the prototype interactively. Package actions and search are fixtures, not backend
operations. Capture creates a private headless Weston display, renders the same GTK
widgets through WidgetPaintable, checks all five PNGs, then removes its own runtime
scratch directory. It does not control or replace the logged-in desktop.

Verified: both locked builds, API execution, five native page captures, Rust formatting.
Not verified: real package transactions, portal routes, isolation, accessibility,
responsive layouts, performance budgets or production installation. See the architecture
proposal for B's required proof. Production tokens are reused without modification.

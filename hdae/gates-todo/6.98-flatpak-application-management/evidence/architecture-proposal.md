# Checkpoint A: architecture and interface proposal

Draft for owner review. Source baseline 5d89185; read-only VM inspection and
upstream API review performed during checkpoint A. No product implementation
or installed configuration changes. This is not a passed integration proof.

## Confirmed defaults

Flathub is enabled on unmanaged systems. Installs default to per-user;
administrators can manage system-wide installations. Notify users about updates
and offer Update all; automatic updates are optional and administrator-configurable.
Do not interrupt running applications. Uninstall retains data by default; deleting
data is an explicit choice limited to the relevant Workspace. Public and
organization-managed repositories are in scope; authentication requirements must
be established before claiming authenticated enterprise repository support.

## Observed starting point

- VM RPM inventory: flatpak and flatpak-libs 1.18.0-2.el10_3.7.aarch64;
  xdg-desktop-portal 1.20.0-2.el10_3.3.aarch64;
  xdg-desktop-portal-gtk 1.15.3-1.el10.aarch64. flatpak-devel is absent.
  This retained VM is not evidence that a fresh Outpost installation includes
  all required dependencies: packaging/outpost.spec does not require Flatpak.
- tools/rpm/install.sh writes default=gtk for portal selection. The installed
  gtk.portal advertises file selection and notifications but no ScreenCast.
  Screen sharing therefore needs an additional integration, not merely a flag.
- Shell workflows.rs requires X-Outpost-Application-ID in discovered desktop
  files. The supervisor independently requires that custom field. Ordinary
  Flatpak exports cannot pass these existing checks as-is.
- Supervisor launch functions overwrite XDG_DATA_DIRS with Outpost theme paths
  and /usr/local/share:/usr/share, omitting Flatpak export directories.
- Existing shell launch-desktop requests go through compositor/supervisor.
  Preserve this authority path; do not launch managed applications directly
  from the management UI on the host.
- Shell uses gtk4 0.11.5. A libflatpak Rust binding exists, but its compatibility
  with this GLib generation and Rocky headers is not yet established. Do not
  add another GTK/GLib stack or patch a dependency to force compatibility.

## Proposed component responsibilities

1. Existing native Applications panel gains management views. GTK and shared
   tokens own layout, focus, accessibility, dialogs and state presentation.
2. A typed application-management adapter owns Flatpak inventory, remote
   metadata and transaction operations, separate from the compositor. Evaluate
   libflatpak with compatible Rust bindings first; determine the minimum native
   dependency and AppStream parsing library during the compile probe.
3. Use a worker/main-context boundary for blocking Flatpak operations. UI gets
   bounded progress and result messages and sends cancellation/consent responses.
   No borrowed GTK widgets cross threads. Close/reopen reconciles real inventory.
4. Keep one installed-app catalog and typed launch identity: application/ref,
   architecture, branch and installation scope, distinct from window identity.
   Resolve against Flatpak inventory rather than trusting arbitrary Exec text.
   Existing non-Flatpak launch behavior remains covered by regression tests.
5. Workspace supervisor owns launch and data views. Candidate design exposes
   installed immutable payloads read-only to isolated Workspaces while writable
   profiles, runtime endpoints and grants remain Workspace-specific. This is a
   hypothesis to prove with Flatpak/bubblewrap and activation helpers, not a
   settled mount or namespace implementation.
6. Administrator restrictions must reach the actual OS/container authority path.
   Per-user writable repositories, alternate installations, local bundles and
   direct CLI operations must be tested. A filtered UI or writable remote filter
   cannot establish an administrator security boundary. No new privileged
   mechanism without review of the existing broker/deferred gate overlap.

## Transaction semantics

Libflatpak runs transactions synchronously and emits signals on that thread.
Its operations are individually atomic; a batch is not all-or-nothing and
completed operations are not rolled back when a later operation fails.
Show individual success/failure and remaining work for Update all. Cancellation
must reconcile inventory rather than imply that completed installations vanished.
Do not terminate running apps for updates; show an available-on-relaunch state
where appropriate. New permissions, repository additions or trust changes require
visible handling rather than automatically answering yes.

## Portal boundary to prove

Reuse xdg-desktop-portal front-end and existing backend interfaces when they meet
Workspace requirements. File chooser access must be limited by the caller's
Workspace view; a host chooser must not inadvertently grant forbidden host files.
Verify app and Workspace identity together, including persistent grants, restart,
D-Bus activation and Flatpak spawn helpers. An app ID alone is not a Workspace ID.

For capture, select only the caller-authorized existing Workspace scene and send
it through PipeWire; never reconstruct application pixels or expose other
Workspaces. Backend choice and consent/session revocation require review before
code. Lock/teardown must revoke or safely cover the stream. The scope is capture,
not remote input control. This overlaps deferred gate 6.1; record the exact
approved subset here without activating its full device scope.

## Native interface wireframe

Conceptual layout, not an implemented screenshot or accepted visual design:

    Applications                                      [Search applications]
    [Installed] [Discover] [Updates 3]                 [Sources and settings]
    ----------------------------------------------------------------------
    [icon] Application name             Available for you        [Open]
           Publisher · Source           Updated version available
    [icon] Another application          Managed by organization   [Details]

Installed preserves quick launch. Discover shows searchable catalog tiles with
name, icon, short description and source. Details shows publisher/source,
installation scope, download/storage estimate and permissions before Install.
Updates shows compact rows with per-app progress and Update all. A persistent
status row keeps ongoing operations visible without shifting action buttons.

Removal confirmation: "Remove application?" explains installation scope and
which Workspaces lose availability. "Also delete data in this Workspace" is
unchecked initially; other Workspace data is untouched. A running app gets a
clear explanation and a safe deferred/retry path, not a forced termination.
Managed actions show the responsible policy and a reason when unavailable.
Offline catalog data carries a stale indication, with Retry and installed apps
still accessible. Loading, empty, cancelled and partially completed states have
native keyboard-accessible actions. Sources/automatic-update controls remain
user-editable unless explicitly restricted.

## Proof sequence and remaining A work

- Compile a disposable API probe against the target headers and the existing
  GLib dependency family; pin the compatible dependency only after success.
- Inventory installed backends and available Flatpak features in a disposable
  VM; document package inputs and required bootstrap services/environment.
- Controlled signed test remote with two fixture versions, distinct sentinel
  data and portal probes. Real-app candidates: a browser and a document editor;
  resolve ARM64 refs/versions before recording them as test inputs.
- Prove launch/child/activation ownership and private data in two isolated
  Workspaces before building the management UI. A host fallback is a failure.
- Define exact repository-authentication scope, permission-change prompts,
  policy enforcement mechanism, portal backend ownership and performance budgets
  before checkpoint A acceptance. Then produce native visual design evidence.
- Retained VM can remain running. Use a separate disposable VM/port for clean
  installation and destructive failure injection; do not reset user test state.

## Sources checked

- [libflatpak API](https://docs.flatpak.org/en/latest/libflatpak-api-reference.html):
  transaction threading, progress, cancellation and per-operation semantics.
- [Flatpak desktop exports](https://docs.flatpak.org/en/latest/conventions.html):
  exported application paths and desktop-entry conventions.
- [Portal backend configuration](https://flatpak.github.io/xdg-desktop-portal/docs/configuration-file.html)
  and [system integration](https://flatpak.github.io/xdg-desktop-portal/docs/system-integration.html).
- [GTK backend interface list](https://github.com/flatpak/xdg-desktop-portal-gtk/blob/main/data/gtk.portal.in):
  checked against the actual installed gtk.portal above.
- [Flatpak command reference](https://docs.flatpak.org/en/latest/flatpak-command-reference.html):
  installation scopes and spawn helper surfaces requiring proof.
- [Rust binding listing](https://docs.rs/crate/libflatpak/latest): candidate only;
  source-page retrieval failed, so no compatibility claim is made.

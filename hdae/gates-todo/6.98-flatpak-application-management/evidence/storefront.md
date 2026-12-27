# Native Applications storefront verification

Approved scope: refined Applications launcher and interactive Discover, on the
existing branch and review VM, followed by owner UI acceptance.

- Shared protocol: five tests pass, including metadata round-trip, bounded
  records, hostile identities, and multiword GNOME Text Editor matching.
- Linux worker: four parser tests and strict Clippy pass. Metadata includes
  categories, cached icons, bounded descriptions and HTTPS publisher screenshots.
  A 150-entry fixture proves the old 100-entry truncation is removed.
- Shell: 62 portable tests pass; display-dependent tests remain explicitly ignored
  in that run. Strict host Clippy passes. RPM input/dependency checks pass.
- Isolated Linux/Weston GTK checks pass: production storefront navigation,
  catalog search beyond entry 100, app details, full-width homogeneous launcher
  allocation, Favorites reset after reopening, and installed search outside
  Favorites. These checks instantiate production widgets, not mockup widgets.
- A macOS display-test attempt failed because GTK requires the main thread;
  the same native checks ran successfully on Linux instead.

Catalog collections are alphabetical, not ranked. The source exposes no reliable
rating/install metrics here. Remote screenshots load only when opening details,
with bounded HTTPS transfers and no shell interpretation. Existing Flatpak
transactions, consent and typed Workspace launches remain authoritative. Catalog
reads and transactions are independent; closing the panel does not cancel work.

Remaining gate criteria (automatic updates, authenticated enterprise sources,
full portal matrix and release qualification) are unchanged and incomplete.
Owner live visual review remains required; tests do not imply gate acceptance.

Real account catalog smoke: 3,086 applications, 3,028 local icons, 3,044 screenshot
entries, and GNOME Text Editor present. The obsolete account design-preview desktop
entry was removed. Final review caught a stale catalog-response navigation race;
page transitions now invalidate older reads, including cache hits. The first RPM
build was stopped before installation to include this correction.

# LTris fullscreen correction

The installed LTris2 2.0.4 Flatpak (net.sourceforge.lgames.LTris,
freedesktop runtime 26.08) requests fullscreen while its initial SDL surface
is 1x1. The captured Outpost trace never acknowledges fullscreen; its content
buffers remain 1x1 and client decorations become 112x38. The same installed
application on an isolated Weston headless output receives a 1280x800
fullscreen configure and immediately switches its viewport and buffers to
1280x800. Logs remain in /home/outpost/ltris-diagnostic.log and
/home/outpost/ltris-weston-client.log on review VM 2222.

The correction handles xdg fullscreen/unfullscreen requests using the existing
Workspace geometry and scene path. Normal/maximized/tiled placement is retained;
fullscreen tracks output resizing and ignores interim fixed-size constraints.
Modal input covers the entire fullscreen application. Requests before identity
classification are retained until the window is mapped.

Validation so far:
- 26 core runtime tests pass locally, including three new fullscreen tests.
- The initial compositor correction compiled with the Rocky Linux toolchain.
- A subsequent full compositor test invocation left the VM unresponsive to SSH.
  The outcome and cause are unknown; do not record it as passed.
- Final configure-state regression and strict Clippy remain unverified.
- No corrected RPM has been deployed and no live Outpost game success claimed.

A VM restart requires owner confirmation because open applications may contain
unsaved work. After recovery inspect the test log, run only the affected
compositor tests serially with bounded time/resources, then build/deploy normally.

# Native desktop qualification

The `desktop-qualification` feature builds a finite real-window capture example.
It is excluded from normal application builds. The example creates an isolated
profile, disables owner startup, renders the actual gallery, captures only its
own framebuffer, and closes automatically. It never opens the serial panel.

```
cargo run -p lumi-ui --example qualify_desktop --features desktop-qualification -- /tmp/new-lumi-capture
```

The output directory must be new. A PID marker permits the same qualification
process to retain its directory across a graphics fallback restart. Capture is
exclusive and bounded; a missing renderer/screenshot ends qualification with an
error instead of waiting for user input.

## Recorded desktop evidence

On this GNOME Wayland/NVIDIA system, normal Wayland startup rendered the native
940×660 gallery successfully. Forcing X11 initially produced `GLXBadFBConfig`.
The native host now retries an OpenGL initialization failure once in a fresh
process using Mesa software rendering, preserving the command arguments and
leaving the service owner separate. An environment marker prevents retry loops.
Application creation, settings, and non-graphics errors do not trigger a retry.

Wayland, explicitly selected software X11, and automatic X11 fallback produced
identical screenshots in the isolated synthetic gallery qualification:

```
4bb0c8aa8baeb3e5fdadfaf6f2bc13a63522c2b854511c592d5aa9afc622e1d3
```

The public sample screenshot is [gallery-native.png](rust-evidence/gallery-native.png).
It contains the embedded Performance Face with the reference's fixed preview
samples, including `4.2 GHz` and `2:35 PM`. The missing-owner message is expected:
this capture intentionally has no service. No personal video or private profile
is included. This proves native window/rendering startup on the tested desktop;
it does not establish Python rasterizer equivalence, full interactive parity,
accessibility, all GPU drivers, or physical-panel qualification.

## Positioned-image window

Passing an image as the example's second argument opens its isolated Media page
and captures `media.png`. The native canvas was exercised with the public RGBA
fixture: fit/center, fixed live-overlay alignment, and reachable media controls
rendered successfully. Separate headless pointer/wheel tests verify pan and
cursor-centered zoom geometry; a fake-owner test verifies prepared PNG upload
and rejection of a changed preview source. No hardware apply was performed.

A video/GIF first-frame framing capture uses the third argument `--video`:

```sh
cargo run -p lumi-ui --example qualify_desktop --features desktop-qualification -- /tmp/new-lumi-video-capture /absolute/path/to/public-fixture.mp4 --video
```

The synthetic `rust/media/fixtures/avc-5fps.mp4` passed this real-window check on
2026-12-04. The capture shows the video first frame, pan/zoom controls and explicit
positioned apply; no owner was started and no panel was contacted. This does not
qualify arbitrary animated sources or physical playback.

The animated AVC and finite-GIF paths were also captured in real isolated windows
on 2026-12-05, using `avc-5fps.mp4` and `preview-repeat-two.gif`. These calls use the
same `--video` qualification path, close automatically and cannot start an owner.
Headless tests independently exercise frame advancement, finite completion,
hidden-preview idleness, typed source identity and apply availability.

## Native file chooser

The Rust portal picker was exercised against an isolated private D-Bus service
on 2026-12-05. The actual rfd/ashpd client sent OpenFile (Face), SaveFile,
OpenFile (image) and OpenFile (video/GIF), receiving the same generated fixture
URI each time. All four returned the exact UTF-8 path containing spaces, ß and
an emoji. The private test bus had no graphical backend and DISPLAY and
WAYLAND_DISPLAY were unset; no real desktop dialog, owner or panel was opened.
An independent external Gio reference harness supplied the portal responses;
normal Rust tests require neither Python nor a portal service.

`qualify_file_picker` is a Rust qualification example requiring the desktop
feature. It refuses to run without the explicit private-bus marker or when a
real display environment is present, bounds each request, and creates a new
JSON result file exclusively. It can be used with another conforming private
portal test service. Unit tests additionally cover duplicate/cancelled choosers,
invalid paths, stale dialog identifiers and changed media drafts. This is not
a claim that every desktop portal backend has been interactively tested.

## VP9 preview capture (2026-12-05)

The real isolated native Media window successfully displayed
`rust/media/fixtures/vp9/hidden.webm` with `qualify_desktop --video`. The saved
`video.png` was visually inspected: synthetic video appears inside the round
preview with overlay and pan/zoom controls. This fixture includes hidden VP9
references. Owner startup was disabled; no personal settings/media or physical
panel were changed. It qualifies preview availability, not every desktop
interaction or physical playback.

## HEVC preview capture (2026-12-05)

`qualify_desktop --video` successfully displayed the public
`rust/media/fixtures/hevc/bframes.mp4` in an isolated native Media window.
`video.png` was visually inspected: the synthetic clip appears in the round
preview with overlay and positioning controls. Owner startup was disabled,
and no production service, settings, video or panel operation changed.

## AV1 native preview (2026-12-05)

The isolated real-window harness successfully loaded and displayed the public
synthetic `rust/media/fixtures/av1/grain.mp4` in the Media page. The captured
first-frame preview, overlay alignment and framing controls were inspected.
Owner startup was disabled and the temporary profile used its own disconnected
socket; no panel/settings operation occurred. This complements the exact I420
references and preview/cache tests, without claiming physical playback or full
interactive desktop parity. Local evidence is under
`/home/sam/dev/lumi-qualification-20261205/av1-desktop/`.

## HEVC Main10 preview (2026-12-05)

The isolated real-window harness loaded the public synthetic Main10
`hevc-main10/rotate90.mp4`, displayed it in portrait orientation with the live
overlay and framing controls, and closed normally after capture. The image was
inspected. Its profile/socket were isolated and owner startup was disabled.
Local evidence is `lumi-qualification-20261205/hevc-main10-desktop/video.png`.
This complements the complete I420 timing/scaling references; it does not prove
exact RGB preview color, HDR handling or physical playback.

## AV1 ten-bit idle preview (2026-12-06)

The public synthetic `av1-main10/grain.webm` passed isolated real-window preview.
The first capture caught a dimmed Working state despite an available video
frame. The qualification gate now also waits for file/device/picker jobs to
finish. The fresh `av1-ten-bit-desktop-ready/video.png` capture was inspected:
the video, overlay and normal framing controls are visible without the busy
modal. Both artifacts remain under the private local qualification directory;
no owner was started and no settings/device command was issued. This proves
window readiness for this clip, not exact RGB color or physical playback.

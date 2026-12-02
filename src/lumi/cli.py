"""lumi CLI — drive a rev C USB-CDC LCD panel from the command line."""
from __future__ import annotations

import argparse
import subprocess
import sys
from contextlib import nullcontext

from lumi import DeviceError
from lumi.log import logger


def _request(args, operation, **params):
    from lumi.service import ServiceClient, ensure_service
    if (args.port != "AUTO" or args.size != '2.1"' or args.width is not None
            or args.height is not None or args.reset):
        raise DeviceError("Device options configure the owner service: use them with lumi daemon. "
                          "Client commands attach to that service without opening another device.")
    try:
        ensure_service()
        return ServiceClient().request(operation, **params)
    except OSError as exc:
        raise DeviceError(f"Could not reach the panel service: {exc}") from exc


def cmd_info(args):
    status = _request(args, "connect")
    print(status["info"])
    print(f"State      : {status['state']}")
    print(f"Display ID : {status['display_id']}")
    print(f"Size       : {status['width']}x{status['height']}")
    if status.get("error"):
        print(f"Last error : {status['error']}")


def cmd_brightness(args):
    _request(args, "brightness", level=args.level)
    print(f"Brightness set to {args.level}")


def _upload(args, mode, transcode=True):
    from pathlib import Path
    path = Path(args.path).resolve()
    rotate = args.rotate
    prepared = nullcontext(path)
    if mode == "video" and transcode:
        from lumi import media
        owner = _request(args, "connect")
        # Prepare media in the client so the service continues live overlays
        # until the actual upload needs exclusive use of the panel.
        prepared = media.prepared_video(path, (owner["width"], owner["height"]), rotate)
        rotate = 0
    with prepared as path:
        result = _request(args, "upload", path=str(path), mode=mode,
                          name=args.name, rotate=rotate,
                          play=not getattr(args, "no_play", False))
    print("Stored -> " + result["destination"])


def cmd_image(args):
    _upload(args, "image", False)


def cmd_video(args):
    _upload(args, "video", not args.no_transcode)


def cmd_gif(args):
    _upload(args, "video")


def cmd_on(args):
    _request(args, "screen_on")
    print("Screen on")


def cmd_off(args):
    _request(args, "screen_off")
    print("Screen off (backlight; the service keeps the connection)")


def cmd_ls(args):
    if args.path in ("video", "images", "img"):
        mode = "video" if args.path == "video" else "image"
        result = _request(args, "library", mode=mode)
    else:
        result = _request(args, "library", path=args.path)
    for name in result["directories"]:
        print(f"  d  {name}/")
    for name in result["files"]:
        print(f"  f  {name}")


def cmd_play(args):
    _request(args, "play", name=args.name)
    print("Playback requested: " + args.name)


def cmd_play_img(args):
    _request(args, "play", name=args.name, mode="image")
    print("Image requested: " + args.name)


def cmd_stop(args):
    _request(args, "stop")
    print("Playback stopped")


def cmd_rm(args):
    result = _request(args, "delete", names=args.names, all_files=args.all)
    for name in result["deleted"]:
        print(f"Delete sent: {name}")


def cmd_df(args):
    stores = _request(args, "capacity")
    if not stores:
        print("No capacity info returned.")
    for index, store in enumerate(stores, 1):
        print(f"Store {index}: {store['used_kb']/1024:.1f} / {store['total_kb']/1024:.1f} MB used"
              f"  ({store['free_kb']/1024:.1f} MB free)")


def cmd_ls_local(args):
    from lumi import media
    files = media.list_local()
    print(f"{media.LOCAL_MEDIA_DIR}  ({len(files)} files)")
    for path in files:
        print(f"  {path.name}  ({path.stat().st_size} B)")


def cmd_daemon(args):
    from lumi.service import run_service
    run_service({"com_port": args.port, "size": args.size, "width": args.width,
                 "height": args.height, "reset": args.reset}, args.image, args.rotate)


def cmd_service(args):
    import time
    from lumi.service import ServiceClient, control_path
    try:
        client = ServiceClient()
        if args.action == 'stop' and getattr(args, 'keep_display', False):
            identity = client.request('ping')
            if 'shutdown_keep_display' not in identity.get('capabilities', []):
                raise DeviceError('This owner cannot preserve the display on shutdown; upgrade it first.')
            result = client.request('shutdown', power_off=False)
        else:
            result = client.request("status" if args.action == "status" else "shutdown")
    except (FileNotFoundError, ConnectionRefusedError):
        print("Panel service is not running.")
        return 1 if args.action == "status" else 0
    except OSError as exc:
        raise DeviceError(f"Could not reach the panel service: {exc}") from exc
    if args.action == "status":
        print(result["info"])
        print(f"State: {result['state']}")
        if result.get("error"):
            print(f"Last error: {result['error']}")
    else:
        print("Finishing any active transfer and stopping the service…")
        deadline = time.monotonic() + 300
        while control_path().exists():
            if time.monotonic() >= deadline:
                raise DeviceError("Service is still stopping. Check its log before removing or upgrading Lumi.")
            time.sleep(.1)
        print("Service stopped.")


def cmd_overlay(args):
    from lumi import overlay, sensors
    if args.list:
        active = overlay.load_config().get("layout")
        for layout in overlay.list_layouts():
            print(f"{layout['id']:<12} {layout['label']}" + (" *" if layout["id"] == active else ""))
        return
    if args.metrics or args.sample:
        metrics = sensors.Metrics()
        metrics.poll()
        if args.sample and metrics.get(args.sample) is None:
            print(f"unknown metric: {args.sample!r} (try: lumi overlay --metrics)")
            return 2
        for key in [args.sample] if args.sample else sorted(metrics.keys()):
            sample = metrics.get(key)
            print(f"{key}: {sample.text if sample.text else str(sample.value) + sample.unit}")
        return
    if args.show:
        import json
        print(json.dumps(overlay.load_config(), indent=2))
        return
    layout = args.layout or args.preset
    if getattr(args, "transfer_mode", None):
        overlay.set_transfer_mode(args.transfer_mode)
    if layout:
        overlay.set_layout(layout)
    if args.bg:
        from pathlib import Path
        _request(args, "show_image", path=str(Path(args.bg).resolve()))
    status = _request(args, "configure_overlay", enabled=not args.off)
    print("Overlay disabled." if args.off else "Overlay enabled in the background service.")
    if status["state"] != "ready":
        print("Settings saved; they will apply when the panel is available.")


def cmd_fonts(args):
    from lumi import font_catalog
    print("Face default: face")
    for entry in font_catalog.entries():
        print(f"builtin:{entry['id']:<23} {entry['category']:<10} {entry['name']}")


def cmd_face(args):
    from lumi import faces, overlay
    if args.action == "list":
        catalog, errors = faces.catalog()
        for face_id, definition in catalog.items():
            print(f"{face_id:<30} {definition['name']}")
        for error in errors:
            print(error, file=sys.stderr)
        return
    if args.action == "import":
        print(faces.import_face(args.path))
        return
    if args.action == "defaults":
        args.id = faces.DEFAULT_FACE_ID
    definition = faces.get(args.id)
    saved = overlay.load_config().get("face_options", {})
    options = dict(saved.get(args.id, {})) if isinstance(saved, dict) and isinstance(saved.get(args.id), dict) else {}
    if args.action in ("reset", "defaults"):
        options = {}
    if getattr(args, "accent", None):
        options["accent"] = args.accent
    if getattr(args, "unit", None):
        options["frequency_unit"] = args.unit
    if getattr(args, "time_format", None):
        options["time_format"] = args.time_format
    if getattr(args, 'interval', None) is not None:
        options['update_interval'] = args.interval
    if getattr(args, "font", None):
        options["font_family"] = args.font
        options.pop("font_style", None)
    for argument in ("backing_color", "backing_opacity"):
        value = getattr(args, argument, None)
        if value is not None:
            options[argument] = value
            if argument.startswith("backing_"):
                options["backing_enabled"] = True
    if getattr(args, "face_backings", False):
        options["backing_enabled"] = False
    options = faces.normalize_options(definition, options)
    if args.action == "duplicate":
        print(faces.duplicate(args.id, args.name, options))
    elif args.action == "export":
        faces.export_face(args.id, args.path, options)
        print("Face exported: " + args.path)
    else:
        result = _request(args, "apply_face", face_id=args.id, options=options)
        print("Face sent to panel." if result["state"] == "ready" else
              "Face saved; the service will restore it when a panel connects.")


def cmd_performance(args):
    from lumi.performance import report
    from lumi.service import ServiceClient
    try:
        result = ServiceClient().request("performance")
    except OSError as exc:
        raise DeviceError("No owner performance report is available. Start Lumi normally to collect measurements: " + str(exc)) from exc
    report(result, args.json)


def cmd_soak(args):
    from lumi.soak import capture
    result = capture(args.output, args.duration, args.interval, args.label)
    print(f"Soak evidence saved to {args.output}: {result['samples']} samples, {result['errors']} errors.")
    return 0 if result['completed'] else 2


def cmd_benchmark(args):
    from lumi.performance import benchmark, report
    report(benchmark(args.face, args.frames, not args.static), args.json)


def cmd_cache(args):
    import json
    from lumi import conversion_cache
    if args.action == "clear":
        conversion_cache.clear()
    result = conversion_cache.info()
    if args.json:
        print(json.dumps(result, indent=2))
    else:
        print(f"Conversion cache: {result['entries']} entries, {result['bytes'] / 1048576:.2f} MiB "
              f"of {result['max_bytes'] / 1048576:.0f} MiB at {result['directory']}")


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="lumi", description="rev C USB-CDC LCD panel driver")
    p.add_argument("--port", default="AUTO", help="COM port (default: AUTO)")
    p.add_argument("--size", default='2.1"', choices=['2.1"', '2.8"', '3.5"', '5"', '8.8"'])
    p.add_argument("--width", type=int, default=None)
    p.add_argument("--height", type=int, default=None)
    p.add_argument("--reset", action="store_true", help="Reset screen on connect")
    sub = p.add_subparsers(dest="cmd", required=True)
    cache = sub.add_parser("cache", help="Inspect or clear regenerable conversion outputs")
    cache.add_argument("action", choices=("status", "clear"), nargs="?", default="status")
    cache.add_argument("--json", action="store_true")
    cache.set_defaults(func=cmd_cache)

    soak = sub.add_parser("soak", help="Record finite read-only evidence from an already running owner")
    soak.add_argument("--output", required=True, help="New JSONL file; existing files are never replaced")
    soak.add_argument("--duration", type=float, default=28800, help="Seconds, up to 86400 (default: eight hours)")
    soak.add_argument("--interval", type=float, default=60, help="Seconds between reports, 10–3600 (default: 60)")
    soak.add_argument("--label", default="", help="Panel/firmware/commit/Face/desktop notes, at most 300 characters")
    soak.set_defaults(func=cmd_soak)
    performance = sub.add_parser("perf", help="Read measurements from the running owner without starting it")
    performance.add_argument("--json", action="store_true")
    performance.set_defaults(func=cmd_performance)
    benchmark = sub.add_parser("benchmark", help="Benchmark a Face with synthetic sensors and no panel I/O")
    benchmark.add_argument("--face", default="builtin:telemetry")
    benchmark.add_argument("--frames", type=int, default=120)
    benchmark.add_argument("--static", action="store_true", help="Keep sample readings unchanged")
    benchmark.add_argument("--json", action="store_true")
    benchmark.set_defaults(func=cmd_benchmark)

    sub.add_parser("fonts", help="List bundled offline fonts").set_defaults(func=cmd_fonts)
    face = sub.add_parser("face", help="Browse, apply, import, or export portable overlay faces")
    actions = face.add_subparsers(dest="action", required=True)
    actions.add_parser("list").set_defaults(func=cmd_face)
    actions.add_parser("defaults").set_defaults(func=cmd_face)
    reset = actions.add_parser("reset")
    reset.add_argument("id")
    reset.set_defaults(func=cmd_face)
    duplicate = actions.add_parser("duplicate")
    duplicate.add_argument("id")
    duplicate.add_argument("--name")
    duplicate.set_defaults(func=cmd_face)
    imported = actions.add_parser("import")
    imported.add_argument("path")
    imported.set_defaults(func=cmd_face)
    for action in ("apply", "export"):
        command = actions.add_parser(action)
        command.add_argument("id")
        if action == "export":
            command.add_argument("path")
        command.add_argument("--accent")
        command.add_argument("--unit", choices=("MHz", "GHz"))
        command.add_argument("--time-format", choices=("12h", "24h"), help="Clock format; 12h includes AM/PM")
        command.add_argument('--interval', type=int, help='Post-frame refresh delay, 2–60 seconds')
        command.add_argument("--font", help="Text font: face, builtin:ID, or asset:ID")
        command.add_argument("--backing-color", help="Custom readout backing #RRGGBB color")
        command.add_argument("--backing-opacity", type=int, help="Readout backing opacity, 0–100 percent")
        command.add_argument("--face-backings", action="store_true", help="Use the Face's original readout styling")
        command.set_defaults(func=cmd_face)

    control = sub.add_parser("service", help="Inspect or stop the owner service without starting it")
    control.add_argument("action", choices=("status", "stop"))
    control.add_argument('--keep-display', action='store_true', help='On stop, leave display/media running for a handoff (supported owners only)')
    control.set_defaults(func=cmd_service)

    sub.add_parser("rollback", help="Restore the previous installed version of Lumi").set_defaults(func=cmd_rollback)
    tidy = sub.add_parser('cleanup', help='Preview or remove verified inactive installations')
    tidy.add_argument('--apply', action='store_true', help='Remove eligible versions after protection checks')
    tidy.add_argument('--keep', type=int, default=1, help='Extra newest inactive versions to retain (default: 1)')
    tidy.add_argument('--json', action='store_true')
    tidy.set_defaults(func=cmd_cleanup)

    doctor = sub.add_parser("doctor", help="Check installation and permissions without opening the panel")
    doctor.add_argument("--json", action="store_true", help="Print a shareable JSON report")
    doctor.add_argument("--desktop", action="store_true", help="Require GUI and sensor dependencies")
    doctor.add_argument("--no-device", action="store_true", help="Skip serial device enumeration")
    doctor.set_defaults(func=cmd_doctor)

    sub.add_parser("info", help="Show detected device info").set_defaults(func=cmd_info)
    sub.add_parser("on", help="Turn screen on").set_defaults(func=cmd_on)
    sub.add_parser("off", help="Turn screen off").set_defaults(func=cmd_off)

    b = sub.add_parser("brightness", help="Set backlight brightness")
    b.add_argument("level", type=int, help="brightness percentage 0-100")
    b.set_defaults(func=cmd_brightness)

    i = sub.add_parser("image", help="Convert & store an image on the panel, then show it")
    i.add_argument("path", help="Image file path")
    i.add_argument("--name", default=None, help="Destination filename on device (default: lumi_<timestamp>.jpg)")
    i.add_argument("--rotate", type=int, default=0,
                   help="Degrees clockwise to pre-rotate (default 0)")
    i.set_defaults(func=cmd_image)

    v = sub.add_parser("video", help="Transcode & upload a video, then play it")
    v.add_argument("path", help="Video file path")
    v.add_argument("--name", default=None, help="Destination filename on device (default: basename)")
    v.add_argument("--rotate", type=int, default=0, help="Degrees CW to rotate (default 0)")
    v.add_argument("--no-transcode", action="store_true", help="Input is already a panel-ready MP4")
    v.add_argument("--no-play", action="store_true", help="Upload without starting playback")
    v.set_defaults(func=cmd_video)

    d = sub.add_parser("daemon", help="Run the persistent panel service; TURNOFF on shutdown")
    d.add_argument("--image", default=None, help="Idle image to show (optional)")
    d.add_argument("--rotate", type=int, default=0, help="Degrees CW for idle image (default 0)")
    d.set_defaults(func=cmd_daemon)

    ls = sub.add_parser("ls", help="List a directory on the device")
    ls.add_argument("path", nargs="?", default="video",
                    help="'video' | 'images' (a.k.a. 'img') | or a full path (default: video library)")
    ls.set_defaults(func=cmd_ls)

    pl = sub.add_parser("play", help="Play a stored video by name")
    pl.add_argument("name", help="filename in /mnt/SDCARD/video/, or a full path")
    pl.set_defaults(func=cmd_play)

    pi = sub.add_parser("play-img", help="Display a stored image by name")
    pi.add_argument("name", help="filename in /mnt/SDCARD/img/, or a full path")
    pi.set_defaults(func=cmd_play_img)

    g = sub.add_parser("gif", help="Convert a GIF to MP4 (cached) and upload+loop")
    g.add_argument("path", help="GIF file path")
    g.add_argument("--name", default=None, help="Destination filename on device")
    g.add_argument("--rotate", type=int, default=0, help="Degrees CW to rotate (default 0)")
    g.add_argument("--no-play", action="store_true", help="Upload without starting playback")
    g.set_defaults(func=cmd_gif)

    sub.add_parser("ls-local", help="List locally cached transcoded media").set_defaults(func=cmd_ls_local)

    sub.add_parser("df", help="Show device storage capacity / free space").set_defaults(func=cmd_df)

    sub.add_parser("stop", help="Stop current playback").set_defaults(func=cmd_stop)

    rm = sub.add_parser("rm", help="Delete file(s) from the device (cmd 102)")
    rm.add_argument("names", nargs="*", help="filename(s) in /mnt/SDCARD/video/, or full paths")
    rm.add_argument("--all", action="store_true", help="Delete every tracked file in the library")
    rm.set_defaults(func=cmd_rm)

    sub.add_parser("gui", help="Launch the PySide6 GUI").set_defaults(func=cmd_gui)

    ov = sub.add_parser("overlay", help="Run/toggle the live overlay (clock, system stats, ...) over the panel")
    ov.add_argument("--on", action="store_true",
                    help="Enable the overlay in the background service")
    ov.add_argument("--off", action="store_true",
                    help="Disable the overlay in config and exit")
    ov.add_argument("--list", action="store_true",
                    help="List available overlay layouts and exit")
    ov.add_argument("--layout", default=None, metavar="ID",
                    help="Select an overlay layout (then run for preview)")
    ov.add_argument("--preset", default=None, metavar="ID",
                    help="Alias of --layout (back-compat)")
    ov.add_argument("--transfer-mode", choices=("auto", "conservative"), help="ROM89 reply-aware overlay timing or original conservative waits")
    ov.add_argument("--metrics", action="store_true",
                    help="List available sensor metrics and exit (no device needed)")
    ov.add_argument("--sample", default=None, metavar="KEY",
                    help="Print one metric value and exit (no device needed)")
    ov.add_argument("--show", action="store_true",
                    help="Print the current overlay config and exit")
    ov.add_argument("--bg", default=None, metavar="IMAGE",
                    help="Static background image instead of the last video")
    ov.set_defaults(func=cmd_overlay)

    return p


def cmd_cleanup(args):
    from lumi.install_cleanup import cleanup
    from lumi.installer import InstallError
    try:
        result = cleanup(apply=args.apply, keep=args.keep)
    except InstallError as exc:
        raise DeviceError(str(exc)) from exc
    if args.json:
        import json
        print(json.dumps(result, indent=2))
    else:
        for row in result['versions']:
            action = 'removed' if row['removed'] else (row['reason'] or ('eligible' if not args.apply else 'preserved after process recheck'))
            print(f"{row['name']}: {action} ({row['bytes']/1024**2:.1f} MiB)")
        print(f"Removed {result['removed_bytes']/1024**3:.2f} GiB." if args.apply else 'Preview only. Use --apply to remove eligible versions.')
    return 0


def cmd_rollback(args):
    from lumi.installer import main as install_main
    return install_main(["--rollback"])


def cmd_doctor(args):
    from lumi.diagnostics import collect_checks, report
    return report(collect_checks(desktop=args.desktop, include_devices=not args.no_device), args.json)


def cmd_gui(args):
    """Launch the PySide6 GUI."""
    try:
        from lumi import gui
    except ImportError as e:
        from lumi.package_install import installation_context
        print('GUI needs PySide6. ' + installation_context().dependency_remedy())
        print(f"({e})")
        return 3
    return gui.main()


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    try:
        result = args.func(args)
    except (DeviceError, OSError, ValueError, subprocess.CalledProcessError) as e:
        logger.error(str(e))
        return 2
    except KeyboardInterrupt:
        return 130
    return result if isinstance(result, int) else 0


if __name__ == "__main__":
    sys.exit(main())

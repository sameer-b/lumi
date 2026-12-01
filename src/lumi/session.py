"""Panel operations owned by a single service thread; no Qt dependencies."""
from __future__ import annotations

import time
from copy import deepcopy
from collections import OrderedDict
from pathlib import Path

from lumi import Device, DeviceError, media, overlay, state
from lumi.performance import Recorder, count, measure
from lumi.sensor_hub import SensorHub


class PanelSession:
    def __init__(self, device_options=None, idle_image=None, idle_rotate=0):
        self.telemetry = Recorder()
        self.sensor_hub = SensorHub(recorder=self.telemetry)
        self._uploads = OrderedDict()
        self.device_options = device_options or {}
        self.idle_image, self.idle_rotate = idle_image, idle_rotate
        self.dev = None
        self.renderer = None
        self.playing = None
        self.face_id = None
        self.connection_state = "disconnected"
        self.last_error = ""
        self.next_connect = 0.0
        self.next_frame = float("inf")
        self.emit = lambda event, *args: None
        self.activity_error = ''

    def _record_application(self, kind, name, identifier=None):
        from lumi.log import logger
        try:
            state.save_application(kind, name, identifier)
            self.activity_error = ''
        except (OSError, ValueError) as exc:
            self.activity_error = str(exc)[:320]
            logger.warning('Display operation completed, but its timestamp could not be saved: %s', self.activity_error)

    def performance(self):
        """Return a snapshot without touching the panel or configuration."""
        from lumi import __version__
        result = self.telemetry.snapshot()
        result['lumi_version'] = __version__
        recent = getattr(self.dev, 'recent_overlay_transfers', ()) if self.dev else ()
        result['recent_overlay_transfers'] = list(recent) if isinstance(recent, tuple) else []
        result['owner'] = {'state': self.connection_state, 'face_id': self.face_id,
                           'last_error': self.last_error, 'media_playing': bool(self.playing)}
        return result

    def status(self):
        dev = self.dev
        try:
            application = state.load_application()
        except (OSError, ValueError) as exc:
            application = None
            self.activity_error = str(exc)[:320]
        return {
            "state": self.connection_state, "error": self.last_error,
            "face_id": self.face_id,
            "last_applied": application, "activity_error": self.activity_error,
            "playing": self.playing, "brightness": state.load_brightness(),
            "width": dev.width if dev else self.device_options.get("width") or 480,
            "height": dev.height if dev else self.device_options.get("height") or 480,
            "info": (f"Connected: {getattr(dev.lcd, 'sub_revision', '?')} "
                     f"ROM {getattr(dev.lcd, 'rom_version', '?')} {dev.width}x{dev.height}"
                     if dev else self.connection_state.replace("_", " ").capitalize()),
            "display_id": str(getattr(dev.lcd, "display_id", "?")) if dev else None,
        }

    def connect(self):
        if self.dev is not None or self.connection_state == "powered_off":
            return self.status()
        self._uploads.clear()
        self.sensor_hub.activate(())
        if time.monotonic() < self.next_connect:
            raise DeviceError(self.last_error or "Panel reconnect is pending; try again shortly.")
        self.connection_state = "connecting"
        try:
            # Validate persisted data before waking or opening the panel.
            brightness = state.load_brightness()
            last = state.load_last()
            cfg = overlay.load_config()
            if cfg.get("enabled"):
                overlay.get_layout(cfg)  # Validate resources before touching the panel.
            self.dev = Device(brightness=brightness, **self.device_options)
            self.connection_state = "ready"
            self.last_error = ""
            if last and last.get("device_name"):
                operation = media.play_image_stored if last.get("kind") == "image" else media.play_stored
                if operation(self.dev.lcd, last["device_name"], stop_first=False):
                    self.playing = last["device_name"]
            elif last and last.get("kind") == "image" and Path(last.get("path", "")).is_file():
                self.dev.show_image(last["path"], rotate=last.get("rotate", 0))
            elif self.idle_image:
                self.dev.show_image(self.idle_image, rotate=self.idle_rotate)
            self._restore_overlay(cfg)
            return self.status()
        except Exception as exc:
            self.lost(exc)
            raise

    def lost(self, error):
        self._uploads.clear()
        self.sensor_hub.activate(())
        if self.dev is not None:
            self.dev.close()
        self.dev = self.renderer = None
        self.playing = None
        self.face_id = None
        self.connection_state = "recovering"
        self.last_error = str(error)
        self.next_connect = time.monotonic() + 5
        self.next_frame = float("inf")

    def _ensure(self):
        self.connect()
        if self.dev is None:
            raise DeviceError("Panel is powered off. Use Screen On or lumi on to wake it.")
        return self.dev

    def _restore_overlay(self, cfg=None):
        cfg = overlay.load_config() if cfg is None else cfg
        self.renderer = self._renderer(cfg) if cfg.get("enabled") else None
        if self.renderer is None:
            self.sensor_hub.activate(())
        self.face_id = cfg.get("face", {}).get("id") if cfg.get("enabled") and cfg.get("layout") == "face" else None
        # Keep the physical-panel-tested decoder settle interval after playback.
        self.next_frame = time.monotonic() + 2 if self.renderer else float("inf")

    def _renderer(self, cfg):
        self.dev.overlay_timing = cfg.get("transfer_mode", "auto")
        layout = overlay.get_layout(cfg)
        saved = cfg.get('face', {})
        explicit_interval = ('update_interval' in saved.get('options', {}) or 'update_interval' in saved.get('definition', {}).get('defaults', {})) if cfg.get('layout') == 'face' else False
        metrics = self.sensor_hub.view(layout.keys, interval=layout.interval if explicit_interval else None)
        return overlay.OverlayRenderer(cfg, panel=self.dev.width, metrics=metrics, prepared_layout=layout)

    def tick(self):
        if self.connection_state == "powered_off":
            return
        if self.dev is None:
            if time.monotonic() >= self.next_connect:
                self.connect()
            return
        if self.renderer and (time.monotonic() >= self.next_frame or getattr(self.renderer, "clock_changed", False) is True):
            try:
                self.renderer.tick(self.dev)
            except OSError as exc:
                self.lost(exc)
                raise
            self.next_frame = time.monotonic() + max(.1, self.renderer.interval)

    def brightness(self, level):
        if type(level) is not int or not 0 <= level <= 100:
            raise ValueError("Brightness must be an integer between 0 and 100.")
        self._ensure().set_brightness(level)
        state.save_brightness(level)
        return self.status()

    def screen_on(self):
        if self.connection_state == "powered_off":
            self.connection_state = "disconnected"
            self.next_connect = 0
        self._ensure().set_brightness(state.load_brightness())
        return self.status()

    def screen_off(self):
        self._ensure().set_brightness(0)
        return self.status()

    def power_off(self):
        self._ensure().screen_off()
        self.close(power_off=False)
        self.connection_state = "powered_off"
        self.playing = None
        return self.status()

    @staticmethod
    def _path(name, mode):
        if not isinstance(name, str) or not name or len(name) > 4096:
            raise ValueError("A nonempty file name is required (maximum 4096 characters).")
        if mode not in ("video", "image"):
            raise ValueError("Library must be video or image.")
        directory = media.IMG_DIR if mode == "image" else media.VIDEO_DIR
        return name if name.startswith("/") else f"{directory}/{name}"

    def library(self, mode="video", path=None):
        dev = self._ensure()
        if mode not in ("video", "image"):
            raise ValueError("Library must be video or image.")
        directory = media.IMG_DIR if mode == "image" else media.VIDEO_DIR
        if path is not None:
            directories, files = media.list_dir(dev.lcd, path)
        else:
            directories = []
            files = media.list_media(dev.lcd) if mode == "video" else media.list_dir(dev.lcd, directory)[1]
        return {"files": files, "directories": directories, "capacity": media.capacity(dev.lcd)}

    def capacity(self):
        return media.capacity(self._ensure().lcd)

    def play(self, name, mode="video"):
        path = self._path(name, mode)
        dev = self._ensure()
        operation = media.play_image_stored if mode == "image" else media.play_stored
        if not operation(dev.lcd, path):
            raise DeviceError("Panel did not confirm playback.")
        state.save_last(mode, path, device_name=path)
        self.playing = path
        self._restore_overlay()
        self._record_application(mode, path.rsplit('/', 1)[-1], path)
        return self.status()

    def stop(self):
        if not media.stop_media(self._ensure().lcd):
            raise DeviceError("Panel did not confirm stopping playback.")
        self.playing = None
        return self.status()

    def show_image(self, path, rotate=0):
        dev = self._ensure()
        media.stop_media(dev.lcd)
        dev.show_image(path, rotate=rotate)
        state.save_last("image", path, rotate=rotate)
        self.playing = None
        self._restore_overlay()
        self._record_application('image', Path(path).name, str(path))
        return self.status()

    def upload(self, path, mode="video", name=None, rotate=0, play=True, source_path=None):
        if mode not in ("video", "image"):
            raise ValueError("Library must be video or image.")
        if not isinstance(path, str) or not Path(path).is_file():
            raise ValueError("Media file does not exist.")
        if type(rotate) is not int or rotate not in (0, 90, 180, 270):
            raise ValueError("Rotation must be 0, 90, 180, or 270.")
        if name is not None:
            destination_name = self._path(name, mode)
            try:
                encoded_name = destination_name.encode("ascii")
            except UnicodeError as exc:
                raise ValueError("Panel file names must use ASCII characters.") from exc
            if len(encoded_name) > 236:
                raise ValueError("Panel upload paths must fit 236 ASCII bytes.")
        dev = self._ensure()
        from lumi.conversion_cache import digest
        self.emit("progress", "Checking media…", -1.)
        with measure("media.fingerprint"):
            key = (digest(path), mode, rotate, name)
        cached = self._uploads.get(key)
        if cached:
            if play:
                try:
                    self.play(cached, mode)
                except DeviceError:
                    self._uploads.pop(key, None)
                else:
                    self._uploads.move_to_end(key)
                    count("media.upload_cache_hits")
                    self.emit("progress", "Reusing stored media", 1.)
                    return {"destination": cached, "reused": True, "status": self.status()}
            else:
                self._uploads.move_to_end(key)
                count("media.upload_cache_hits")
                return {"destination": cached, "reused": True, "status": self.status()}
        count("media.upload_cache_misses")
        progress = lambda stage, fraction: self.emit("progress", stage, fraction)
        if mode == "image":
            destination = media.upload_image(dev, path, dest_name=name, play=play,
                                             rotate=rotate, progress=progress)
        else:
            destination = dev.upload_video(path, dest_name=name, play=play, rotate=rotate,
                                           transcode=False, progress=progress)
        if not destination:
            raise DeviceError("Panel did not confirm the upload.")
        for old_key, old_path in list(self._uploads.items()):
            if old_path == destination:
                self._uploads.pop(old_key)
        if play:
            state.save_last(mode, source_path or path, device_name=destination, rotate=rotate)
            self.playing = destination
            self._restore_overlay()
            self._record_application(mode, destination.rsplit('/', 1)[-1], destination)
        else:
            self.playing = None  # Both upload paths stop the previous decoder.
        self._uploads[key] = destination
        while len(self._uploads) > 128:
            self._uploads.popitem(last=False)
        return {"destination": destination, "reused": False, "status": self.status()}

    def delete(self, names=None, mode="video", all_files=False, resume=False):
        if not isinstance(names, list) or len(names) > 256 or not all(isinstance(n, str) for n in names):
            raise ValueError("Provide at most 256 file names.")
        dev = self._ensure()
        if all_files:
            names = self.library(mode)["files"]
        targets = [self._path(name, mode) for name in names]
        killed_playing = self.playing in targets
        if killed_playing:
            media.stop_media(dev.lcd)
        deleted = []
        for index, path in enumerate(targets):
            # This firmware provides no delete ACK; retain the existing
            # send-then-refresh behavior rather than inventing confirmation.
            media.delete_file(dev.lcd, path)
            for key, cached in list(self._uploads.items()):
                if cached == path:
                    self._uploads.pop(key)
            state.forget_upload(path)
            deleted.append(path)
            self.emit("progress", f"Deleting {index + 1}/{len(targets)}…", (index + 1) / len(targets))
        if killed_playing:
            state.clear_last()
            self.playing = None
            if resume:
                remaining = [name for name in self.library(mode)["files"]
                             if self._path(name, mode) not in targets]
                if remaining:
                    self.play(remaining[0], mode)
        return {"deleted": deleted, "status": self.status()}

    def configure_overlay(self, enabled=True):
        if type(enabled) is not bool:
            raise ValueError("Overlay enabled must be a boolean.")
        overlay.set_enabled(enabled)
        self.face_id = None
        dev = self.dev
        if dev is None:
            self.renderer = None
            self.next_frame = float("inf")
            return self.status()
        if enabled:
            cfg = overlay.load_config()
            self.renderer = self._renderer(cfg)
            if not self.renderer.tick(dev):
                raise DeviceError("Overlay frame could not be sent; see the service log.")
            self.next_frame = time.monotonic() + max(.1, self.renderer.interval)
            self.face_id = cfg.get("face", {}).get("id") if cfg.get("layout") == "face" else None
        else:
            self.renderer = None
            self.sensor_hub.activate(())
            self.next_frame = float("inf")
            dev.clear_overlay()
        self._record_application('overlay', cfg['face']['definition']['name'] if enabled and cfg.get('layout') == 'face' else (f"{cfg['layout']} overlay" if enabled else 'Overlay off'))
        return self.status()

    def apply_face(self, face_id, options=None):
        from lumi import faces
        definition = faces.get(face_id)
        old = overlay.load_config()
        saved_options = old.get("face_options", {})
        previous_options = saved_options.get(face_id, {}) if isinstance(saved_options, dict) else {}
        chosen = faces.normalize_options(definition, previous_options if options is None else options)
        if set(faces.BACKGROUND_DEFAULTS).intersection(chosen):
            # Older releases must reject a newer active snapshot without
            # classifying its local styling as corruption and restoring backups.
            definition["schema_version"] = max(4, definition["schema_version"])
        requested = dict(chosen)
        if faces.FONT_OPTIONS.intersection(chosen) or "time_format" in chosen or faces.CONTROL_OPTIONS.intersection(chosen):
            definition = faces.with_options(definition, chosen)
            chosen = dict(definition["defaults"])
        faces.check_budget(definition, chosen)
        size = self.device_options.get("size", '2.1"')
        dimensions = ((self.dev.width, self.dev.height) if self.dev else
                      (self.device_options.get("width") or 480, self.device_options.get("height") or 480))
        if size != '2.1"' or dimensions != (480, 480):
            raise faces.FaceError("Faces currently support the 2.1-inch round 480×480 panel only.")
        from lumi import font_catalog
        font_catalog.materialize(definition)
        faces.face_assets.materialize_images(definition)
        candidate = deepcopy(old)
        candidate.update(enabled=True, layout="face", face={"id": face_id, "definition": definition, "options": chosen})
        candidate["face_options"] = dict(saved_options) if isinstance(saved_options, dict) else {}
        candidate["face_options"][face_id] = requested
        if self.dev is None:
            overlay.save_face_selection(candidate, face_id)
            return self.status()
        previous_renderer, previous_face = self.renderer, self.face_id
        renderer = self._renderer(candidate)
        try:
            if not renderer.tick(self.dev):
                raise faces.FaceError("Face frame could not be sent; see the service log.")
            overlay.save_face_selection(candidate, face_id)
        except OSError:
            # A partial serial transfer must be recovered by reopening the
            # session, never by sending another frame into the broken stream.
            raise
        except Exception as exc:
            try:
                if old.get("enabled"):
                    previous_renderer = previous_renderer or self._renderer(old)
                    previous_renderer.reset()
                    if not previous_renderer.tick(self.dev):
                        raise DeviceError("Previous overlay could not be sent.")
                else:
                    self.dev.clear_overlay()
                    previous_renderer, previous_face = None, None
                    self.sensor_hub.activate(())
                overlay.save_face_selection(old, face_id)
                self.renderer, self.face_id = previous_renderer, previous_face
                self.next_frame = time.monotonic() + max(.1, previous_renderer.interval) if previous_renderer else float("inf")
            except OSError:
                raise
            except Exception as recovery:
                raise DeviceError(f"Face change failed ({exc}); recovery also failed ({recovery}). Check the service log.") from exc
            raise DeviceError(f"Face change failed ({exc}); previous overlay restored.") from exc
        self.renderer, self.face_id = renderer, face_id
        self.next_frame = time.monotonic() + max(.1, renderer.interval)
        self._record_application('face', definition['name'], face_id)
        return self.status()

    def close(self, power_off=True):
        self._uploads.clear()
        self.sensor_hub.close()
        self.renderer = None
        self.face_id = None
        self.next_frame = float("inf")
        if self.dev:
            try:
                if power_off:
                    self.dev.screen_off()
            finally:
                self.dev.close()
                self.dev = None

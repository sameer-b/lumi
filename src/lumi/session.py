"""Panel operations owned by a single service thread; no Qt dependencies."""
from __future__ import annotations

import time
from pathlib import Path

from lumi import Device, DeviceError, media, overlay, state


class PanelSession:
    def __init__(self, device_options=None, idle_image=None, idle_rotate=0):
        self.device_options = device_options or {}
        self.idle_image, self.idle_rotate = idle_image, idle_rotate
        self.dev = None
        self.renderer = None
        self.playing = None
        self.connection_state = "disconnected"
        self.last_error = ""
        self.next_connect = 0.0
        self.next_frame = float("inf")
        self.emit = lambda event, *args: None

    def status(self):
        dev = self.dev
        return {
            "state": self.connection_state, "error": self.last_error,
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
        if time.monotonic() < self.next_connect:
            raise DeviceError(self.last_error or "Panel reconnect is pending; try again shortly.")
        self.connection_state = "connecting"
        try:
            # Validate persisted data before waking or opening the panel.
            brightness = state.load_brightness()
            last = state.load_last()
            cfg = overlay.load_config()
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
        if self.dev is not None:
            self.dev.close()
        self.dev = self.renderer = None
        self.playing = None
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
        self.renderer = overlay.OverlayRenderer(cfg, panel=self.dev.width) if cfg.get("enabled") else None
        # Keep the physical-panel-tested decoder settle interval after playback.
        self.next_frame = time.monotonic() + 2 if self.renderer else float("inf")

    def tick(self):
        if self.connection_state == "powered_off":
            return
        if self.dev is None:
            if time.monotonic() >= self.next_connect:
                self.connect()
            return
        if self.renderer and time.monotonic() >= self.next_frame:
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
        return self.status()

    def upload(self, path, mode="video", name=None, rotate=0, play=True):
        if mode not in ("video", "image"):
            raise ValueError("Library must be video or image.")
        if not isinstance(path, str) or not Path(path).is_file():
            raise ValueError("Media file does not exist.")
        if type(rotate) is not int or rotate not in (0, 90, 180, 270):
            raise ValueError("Rotation must be 0, 90, 180, or 270.")
        dev = self._ensure()
        progress = lambda stage, fraction: self.emit("progress", stage, fraction)
        if mode == "image":
            destination = media.upload_image(dev, path, dest_name=name, play=play,
                                             rotate=rotate, progress=progress)
        else:
            destination = dev.upload_video(path, dest_name=name, play=play, rotate=rotate,
                                           transcode=False, progress=progress)
        if not destination:
            raise DeviceError("Panel did not confirm the upload.")
        if play:
            state.save_last(mode, path, device_name=destination, rotate=rotate)
            self.playing = destination
            self._restore_overlay()
        else:
            self.playing = None  # Both upload paths stop the previous decoder.
        return {"destination": destination, "status": self.status()}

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
        dev = self.dev
        if dev is None:
            self.renderer = None
            self.next_frame = float("inf")
            return self.status()
        if enabled:
            self.renderer = overlay.OverlayRenderer(overlay.load_config(), panel=dev.width)
            if not self.renderer.tick(dev):
                raise DeviceError("Overlay frame could not be sent; see the service log.")
            self.next_frame = time.monotonic() + max(.1, self.renderer.interval)
        else:
            self.renderer = None
            self.next_frame = float("inf")
            dev.clear_overlay()
        return self.status()

    def close(self, power_off=True):
        self.renderer = None
        self.next_frame = float("inf")
        if self.dev:
            try:
                if power_off:
                    self.dev.screen_off()
            finally:
                self.dev.close()
                self.dev = None

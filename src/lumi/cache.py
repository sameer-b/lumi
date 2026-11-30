"""Small thread-safe LRU cache with entry and byte limits."""
from collections import OrderedDict
import threading


class ByteCache:
    def __init__(self, max_entries=64, max_bytes=8 * 1024 * 1024):
        self.max_entries, self.max_bytes = max_entries, max_bytes
        self._items = OrderedDict()
        self._bytes = 0
        self._lock = threading.Lock()

    def get(self, key):
        with self._lock:
            item = self._items.get(key)
            if item is None:
                return None
            self._items.move_to_end(key)
            return item[0]

    def put(self, key, value, size):
        if type(size) is not int or size < 0:
            raise ValueError("Cache item size must be a nonnegative integer.")
        with self._lock:
            previous = self._items.pop(key, None)
            if previous is not None:
                self._bytes -= previous[1]
            if size > self.max_bytes or self.max_entries < 1:
                return
            self._items[key] = (value, size)
            self._bytes += size
            while len(self._items) > self.max_entries or self._bytes > self.max_bytes:
                _, (_, removed) = self._items.popitem(last=False)
                self._bytes -= removed

    def clear(self):
        with self._lock:
            self._items.clear()
            self._bytes = 0

    def info(self):
        with self._lock:
            return {"entries": len(self._items), "bytes": self._bytes,
                    "max_entries": self.max_entries, "max_bytes": self.max_bytes}

"""Isolated native image/font inspection worker for Face imports."""
import json
from pathlib import Path
import resource
import sys


def main():
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    resource.setrlimit(resource.RLIMIT_CPU, (4, 4))
    resource.setrlimit(resource.RLIMIT_AS, (512 * 1024 * 1024, 512 * 1024 * 1024))
    resource.setrlimit(resource.RLIMIT_FSIZE, (65536, 65536))
    from lumi.face_assets import inspect_bytes
    output = Path(sys.argv[2])
    try:
        request = json.loads(Path(sys.argv[1]).read_text())
        result = {name: inspect_bytes(Path(asset["path"]).read_bytes(), asset["kind"])
                  for name, asset in request.items()}
        output.write_text(json.dumps(result))
        return 0
    except Exception as exc:
        output.write_text(json.dumps({"error": str(exc)[:300]}))
        return 2


if __name__ == "__main__":
    sys.exit(main())

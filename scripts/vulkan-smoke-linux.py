"""Run the Linux GPU probe against a private Vulkan layer registration."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    if len(sys.argv) != 3:
        raise SystemExit("Usage: vulkan-smoke-linux.py <probe executable> <layer .so>")
    probe, library = (Path(arg).resolve(strict=True) for arg in sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="dk2b-vulkan-") as directory:
        root = Path(directory)
        manifests = root / "vulkan" / "implicit_layer.d"
        manifests.mkdir(parents=True)
        (manifests / "dk2b-overlay.json").write_text(json.dumps({
            "file_format_version": "1.2.0",
            "layer": {
                "name": "VK_LAYER_DK2B_overlay", "type": "GLOBAL",
                "library_path": str(library), "api_version": "1.3.0",
                "implementation_version": "1", "description": "dk2b GPU probe",
                "disable_environment": {"DK2B_DISABLE_VULKAN": "1"},
            },
        }), encoding="utf-8")
        subprocess.run([probe], check=True, timeout=90, env={
            **os.environ, "XDG_DATA_HOME": directory, "DK2B_VULKAN_TEST": "1",
            "DK2B_VULKAN_ENDPOINT": str(root / "endpoint.json"),
        })


if __name__ == "__main__":
    main()

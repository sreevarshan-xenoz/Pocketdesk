"""Fail if anything but AccessKit uses a zbus older than 6.9 (CI).

.cargo/audit.toml ignores RUSTSEC-2026-0724 (zbus < 6.9) for AccessKit's
D-Bus side alone, and cargo audit cannot say whose zbus it ignores. Goes with
that entry.
"""

import json
import subprocess
import sys

ALLOWED = {"accesskit_unix", "atspi-common", "atspi-proxies"}


def old(version):
    major, minor = (int(part) for part in version.split(".")[:2])
    return (major, minor) < (6, 9)


def users(metadata):
    """The packages that depend on an old zbus themselves, by name."""
    packages = {p["id"]: p for p in metadata["packages"]}
    outdated = {
        i for i, p in packages.items() if p["name"] == "zbus" and old(p["version"])
    }
    return {
        packages[node["id"]]["name"]
        for node in metadata["resolve"]["nodes"]
        if outdated & set(node["dependencies"])
    }


def main():
    metadata = json.loads(
        subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked", "--all-features"])
    )
    found = users(metadata)
    print("zbus before 6.9 is used by:", ", ".join(sorted(found)) or "nothing")
    if not found:
        print("Drop RUSTSEC-2026-0724 from .cargo/audit.toml, and this check.")
    others = found - ALLOWED
    if others:
        sys.exit(f"Not AccessKit's: {', '.join(sorted(others))}. Move to zbus 6.9.")


if __name__ == "__main__":
    main()

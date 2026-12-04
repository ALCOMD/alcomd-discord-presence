"""Assemble the Discord Presence extension archive."""

import argparse
from pathlib import Path
import zipfile


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--component", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    if args.out.suffix != ".alcomdextension":
        parser.error("output must end in .alcomdextension")

    template = Path(__file__).resolve().parents[1] / "alcomd-extension.toml"
    manifest = template.read_bytes()
    component = args.component.read_bytes()
    if not component.startswith(b"\x00asm\x0d\x00\x01\x00") or len(component) > 32 * 1024 * 1024:
        parser.error("a bounded WebAssembly component is required")
    entries = {
        "alcomd-extension.toml": manifest,
        "component/extension.wasm": component,
    }
    with zipfile.ZipFile(args.out, "x", compression=zipfile.ZIP_STORED, allowZip64=False) as archive:
        for path, data in sorted(entries.items()):
            archive.writestr(zipfile.ZipInfo(path), data)
    print(args.out)


if __name__ == "__main__":
    main()

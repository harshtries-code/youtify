"""Bundle the verified Windows x64 build without copying profiles or test logs."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile


ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "target" / "Youtify-Windows-current"


def inventory():
    command = ["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
               "--filter-platform", "x86_64-pc-windows-msvc"]
    data = json.loads(subprocess.check_output(command, cwd=ROOT))
    lines = ["Cargo dependency inventory for Windows x64 (includes build and test dependencies).",
             "License expressions are from the locked manifests. Available notices follow.",
             "See NOTICE.md for the application, third-party assets and media libraries.", ""]
    texts = {}
    for package in sorted(data["packages"], key=lambda p: (p["name"], p["version"])):
        if package["id"] == data["resolve"]["root"]:
            continue
        name = package["name"] + " " + package["version"]
        lines.append(name + "    " + (package["license"] or "see package license"))
        directory = Path(package["manifest_path"]).parent
        for file in sorted(directory.iterdir()):
            if not file.is_file() or not file.name.upper().startswith(("LICENSE", "COPYING", "NOTICE")):
                continue
            if file.suffix.lower() not in ("", ".txt", ".md", ".rst"):
                continue
            content = file.read_text(encoding="utf-8-sig", errors="replace").strip()
            if content:
                texts.setdefault(content, []).append(name)
    for content, names in texts.items():
        lines.extend(["", "=" * 72, ", ".join(names), "", content])
    return "\n".join(lines) + "\n"


def package():
    edition = "Youtify"
    folder = OUTPUT / edition
    files = {name: folder / name for name in ("youtify.exe", "libmpv-2.dll")}
    for path in files.values():
        if not path.is_file():
            raise FileNotFoundError(path)
    for name in ("LICENSE", "NOTICE.md", "PRIVACY.md", "licenses/Apache-2.0.txt", "assets/services.env"):
        files[name] = ROOT / name
    for path in sorted((ROOT / "assets" / "fonts").glob("LICENSE-*.txt")):
        files["licenses/" + path.name] = path
    instructions = (
        "Youtify | Windows x64 | unsigned local preview\n\n"
        "Extract the whole ZIP into its own folder. Launch youtify.exe.\n"
        "Keep all included files together. Spotify requires the Edge WebView2 Runtime.\n"
        "See LICENSE, NOTICE.md, PRIVACY.md and THIRD-PARTY.txt.\n"
        "For local evaluation. Review source and binary redistribution requirements before publishing.\n"
    )
    for name, content in (("READ-ME.txt", instructions), ("THIRD-PARTY.txt", inventory())):
        files[name] = folder / name
        files[name].write_text(content, encoding="utf-8")
    archive = OUTPUT / "Youtify-Windows-x64.zip"
    with ZipFile(archive, "w", compression=ZIP_DEFLATED, compresslevel=4) as bundle:
        for name, origin in files.items():
            target = folder / name
            if target != origin:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(origin.read_bytes())
            bundle.write(target, edition + "/" + name)
    with ZipFile(archive) as bundle:
        for name, path in files.items():
            if bundle.read(edition + "/" + name) != path.read_bytes():
                raise ValueError(f"Mismatch in {archive.name} for {name}")
    return [archive, *(p for p in files.values() if p.suffix in {".exe", ".dll"})]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=OUTPUT, help="Directory containing the staged Youtify subfolder")
    parser.add_argument("--inventory-only", type=Path, help="Write dependency notices for the installer and portable ZIP")
    args = parser.parse_args()
    if args.inventory_only:
        args.inventory_only.write_text(inventory(), encoding="utf-8")
        raise SystemExit(0)
    OUTPUT = args.output.resolve()
    checksums = []
    for item in package():
        with item.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        checksums.append(f"{digest}  {item.relative_to(OUTPUT).as_posix()}")
    (OUTPUT / "SHA256SUMS.txt").write_text("\n".join(checksums) + "\n", encoding="ascii")

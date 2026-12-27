"""Build and validate the small, explicit end-user package (standard library only)."""
from pathlib import Path
import hashlib
import zipfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
FILES = ["KeepMyHUD.dll", "KeepMyHUD.ini", "README.md", "CHANGELOG.md",
         "LICENSE", "THIRD-PARTY-NOTICES.md", "NativeSettings-KeepMyHUD.xml"]


def sha(data):
    return hashlib.sha256(data).hexdigest()


def main():
    dist = ROOT / "dist"
    payload = {}
    for name in FILES:
        source = dist / name if name == "KeepMyHUD.dll" else ROOT / name
        data = source.read_bytes()
        if name != "KeepMyHUD.dll":
            data.decode("utf-8")
            (dist / name).write_bytes(data)
        payload[name] = data
    for name in FILES:
        if name not in ("LICENSE", "NativeSettings-KeepMyHUD.xml"):
            assert VERSION.encode() in payload[name], name
    assert b"Debug=false" in payload["KeepMyHUD.ini"]
    # No workstation path in either text or PE strings (UTF-8 and UTF-16LE).
    home = str(Path.home())
    for data in payload.values():
        for path in [str(ROOT), home, str(ROOT).replace("\\", "/"), home.replace("\\", "/")]:
            for encoding in ["utf-8", "utf-16le"]:
                assert path.encode(encoding).lower() not in data.lower(), path
    output = dist / f"KeepMyHUD-{VERSION}-windows-x64.zip"
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name in FILES:
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.create_system = 0
            info.external_attr = 0x20
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, payload[name], compresslevel=9)
    with zipfile.ZipFile(output) as z:
        assert z.namelist() == FILES
        assert z.testzip() is None
        for name in FILES:
            assert z.read(name) == payload[name]
    checksums = (f"{sha(payload['KeepMyHUD.dll'])}  KeepMyHUD.dll\n"
                 f"{sha(output.read_bytes())}  {output.name}\n")
    (dist / "SHA256SUMS.txt").write_text(checksums, encoding="ascii")
    print(checksums, end="")
    print(f"ZIP: {output.stat().st_size} bytes, {len(FILES)} verified files")


if __name__ == "__main__":
    main()

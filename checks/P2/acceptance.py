"""Compile generated consumers and inspect native package contents on this host."""
import json
from pathlib import Path
import platform
import subprocess
import zipfile
import tempfile

if platform.system()=="Darwin":
    subprocess.run(["scripts/package-native","apple"],check=True)
subprocess.run(["scripts/package-native","kotlin"],check=True)
native=Path(".local/native")
lib=next(Path("kotlin/build/libs").glob("*.jar"))
with zipfile.ZipFile(lib) as jar:
    paths=jar.namelist()
    assert any(p.endswith("Messenger.class") for p in paths)
    assert any(p.endswith((".dylib",".so")) for p in paths)
    assert not any(p.endswith((".pem",".p8",".sqlite",".key")) for p in paths)
    # The generated wrapper's dependency metadata and native library contain no app secrets.
    with tempfile.TemporaryDirectory(dir=native) as directory:
        for name in paths:
            if name.endswith((".properties",".xml",".json",".MF")):
                Path(directory,Path(name).name).write_bytes(jar.read(name))
        subprocess.run(["gitleaks","dir","--no-banner","--redact=100",directory],check=True)
assert "matrix-sdk-ffi" not in Path("ffi/Cargo.toml").read_text()
manifest=Path("Package.swift").read_text()
assert ".binaryTarget" in manifest and "url:" not in manifest and "checksum:" not in manifest
for filename in ["kotlin-sha256.json"]+(["apple-sha256.json"] if platform.system()=="Darwin" else []):
    assert all(Path(p).is_file() for p in json.loads((native/filename).read_text()))
print("P2 generated bindings, package inventory and local consumer checks passed")

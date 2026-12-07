"""Resolve local UPFs or install the versioned SSSP PBE efficiency library."""

import hashlib
import json
import os
import shutil
import tarfile
import tempfile
import urllib.request
from pathlib import Path

from platformdirs import user_data_dir

FAMILY = "SSSP_1.3.0_PBE_efficiency"
SOURCE = "https://archive.materialscloud.org/api/records/rcyfm-68h65/files"
CHECKSUM = {"json": "3153c4b20fc90a44fba0236627525644", "tar.gz": "a58f1b3373f330179fd0832c48bb9a52"}


def cache():
    return (
        Path(os.environ.get("GAMMA_DATA_DIR") or user_data_dir("gamma", appauthor=False, roaming=True))
        / "pseudos"
        / FAMILY
    )


def digest(path, method="md5"):
    h = hashlib.new(method)
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def fetch():
    target = cache()
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as tmp:
        stage = Path(tmp)
        for ext, checksum in CHECKSUM.items():
            file = stage / f"{FAMILY}.{ext}"
            with (
                urllib.request.urlopen(f"{SOURCE}/{file.name}/content", timeout=120) as src,
                file.open("wb") as dst,
            ):
                shutil.copyfileobj(src, dst)
            if digest(file) != checksum:
                raise ValueError(f"checksum mismatch for {file.name}")
        catalog = json.loads((stage / f"{FAMILY}.json").read_bytes())
        files = {row["filename"]: row["md5"] for row in catalog.values()}
        library = stage / "library"
        library.mkdir()
        with tarfile.open(stage / f"{FAMILY}.tar.gz") as archive:
            for member in archive:
                name = Path(member.name).name
                if member.isfile() and name in files:
                    with archive.extractfile(member) as src, (library / name).open("wb") as dst:
                        shutil.copyfileobj(src, dst)
        for name, checksum in files.items():
            if digest(library / name) != checksum:
                raise ValueError(f"checksum mismatch for {name}")
        (library / "catalog.json").write_text(json.dumps(catalog))
        # Each file is complete before becoming visible, including during a reinstall.
        target.mkdir(exist_ok=True)
        for file in sorted(library.iterdir(), key=lambda p: p.name == "catalog.json"):
            os.replace(file, target / file.name)
    return target


def resolve(settings, base, symbols):
    family = settings.get("family", "local")
    if family == "sssp-efficiency":
        if settings.get("functional", "PBE").upper() != "PBE":
            raise ValueError("the SSSP efficiency library uses PBE")
        folder = cache()
        if not (folder / "catalog.json").is_file():
            raise ValueError("install the SSSP library with python -m gamma_dft fetch-sssp")
        catalog = json.loads((folder / "catalog.json").read_bytes())
        result = {s: folder / catalog[s]["filename"] for s in symbols}
        for s, path in result.items():
            if digest(path) != catalog[s]["md5"]:
                raise ValueError(f"checksum mismatch for {path.name}")
        cutoffs = {
            key: max(catalog[symbol][field] for symbol in symbols)
            for key, field in [("ecutwfc_ry", "cutoff_wfc"), ("ecutrho_ry", "cutoff_rho")]
        }
        return result, cutoffs
    if family != "local":
        raise ValueError(f"unknown pseudopotential family {family}")
    folder = base / os.environ.get("GAMMA_DFT_PSEUDO_DIR", settings.get("pseudo_dir", "."))
    return {s: folder / settings["pseudos"][s] for s in symbols}, {}

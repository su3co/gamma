"""Download the norm-conserving PBE silicon UPF used by both examples."""

import argparse
import hashlib
import os
import tempfile
from pathlib import Path
from urllib.request import urlopen

NAME = "Si.pbe-mt_fhi.UPF"
URL = f"https://pseudopotentials.quantum-espresso.org/upf_files/{NAME}"
SHA256 = "5601000af9a137ac3b99f14294143af8306863fd047157a41d626b01f2e01ebb"


def fetch(directory):
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / NAME
    if path.exists():
        if hashlib.sha256(path.read_bytes()).hexdigest() != SHA256:
            raise ValueError(f"{path} already exists with a different checksum")
        return path
    with urlopen(URL, timeout=60) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError(f"checksum mismatch for {NAME}")
    with tempfile.NamedTemporaryFile(dir=directory, delete=False) as f:
        f.write(data)
    os.replace(f.name, path)
    return path


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dir", type=Path, default=Path(__file__).parent / "pseudo")
    print(fetch(parser.parse_args().dir))

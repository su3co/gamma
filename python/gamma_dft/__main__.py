import argparse
import json
import sys
from pathlib import Path

from .fit import fit
from .pseudos import fetch
from .runner import run


def main():
    parser = argparse.ArgumentParser(prog="python -m gamma_dft")
    sub = parser.add_subparsers(dest="action", required=True)
    cmd = sub.add_parser("run")
    cmd.add_argument("file", type=Path)
    cmd.add_argument("--out", required=True, type=Path)
    sub.add_parser("fetch-sssp")
    cmd = sub.add_parser("fit")
    cmd.add_argument("meta", type=Path)
    cmd.add_argument("low_nm", type=float)
    cmd.add_argument("high_nm", type=float)
    cmd.add_argument("reference_nm", type=float)
    args = parser.parse_args()
    if args.action == "fetch-sssp":
        print(fetch())
    elif args.action == "fit":
        print(
            json.dumps(
                fit(json.loads(args.meta.read_bytes()), args.low_nm, args.high_nm, args.reference_nm),
                allow_nan=False,
            )
        )
    else:
        result = run(args.file.resolve(), args.out.resolve())
        print(f"{result['formula']} · {result['energy_ev']:.6f} eV")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, RuntimeError) as error:
        sys.exit(str(error))

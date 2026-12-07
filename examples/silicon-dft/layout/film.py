"""Footprint of the silicon box used in the film-pulse FDTD input."""

import json
from pathlib import Path

import gdstk

root = Path(__file__).resolve().parents[1]
spec = json.loads((root / "sims/film-pulse.json").read_text())
film = next(s["shape"] for s in spec["structures"] if s["name"] == "film")
lib = gdstk.Library()
cell = lib.new_cell("silicon_film")
lo, hi = [[v * 1e6 for v in film[k][:2]] for k in ("min", "max")]
cell.add(gdstk.rectangle(lo, hi, layer=1))
lib.write_gds(root / "layout/film.gds")

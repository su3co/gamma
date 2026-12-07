"""Plan view of the silicon boxes in the checked-in atomsim study."""

import json
from pathlib import Path

import gdstk

root = Path(__file__).resolve().parents[1]
model = json.loads((root / "studies/structure.json").read_text())["model"]
lib = gdstk.Library()
cell = lib.new_cell("gyroscope")
layers = {"silicon": 1, "anchor": 2, "dp": 3, "dn": 3, "sp": 4, "sn": 4}
for body in model["bodies"]:
    lo, hi = [[v * 1e6 for v in body[k][:2]] for k in ("min", "max")]
    cell.add(gdstk.rectangle(lo, hi, layer=layers[body["material"]]))
lib.write_gds(root / "layout/structure.gds")

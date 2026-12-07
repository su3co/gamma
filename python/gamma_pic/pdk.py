"""gdsfactory PDKs for gamma: which are installed, their cells and parameters,
a cell built to GDS, and the PDK's layer stack as gamma's ``stack.toml``.

The hub runs this file with the project's interpreter (``python -m gamma_pic.pdk``
works the same)::

    python pdk.py list               # the PDKs gamma knows and whether each is installed (no imports)
    python pdk.py serve MODULE       # load a PDK once, then answer requests (JSON lines on stdin)

A request is ``{"op": "info"}``, ``{"op": "build", "cell": ..., "settings": {...}, "gds": path}``
or ``{"op": "stack"}``; each answer is one JSON line on stdout. Everything else the PDK
prints goes to stderr.

In a project script, :func:`activate` activates the PDK that ``gamma.toml`` names
(``[layout] pdk``), else gdsfactory's generic PDK.
"""

from __future__ import annotations

import functools
import importlib
import importlib.metadata
import importlib.util
import inspect
import json
import os
import sys
import time
from pathlib import Path

# Open-source gdsfactory PDKs (pip packages). `module` holds a `PDK`.
KNOWN = [
    {"module": "gdsfactory.gpdk", "package": "gdsfactory", "title": "Generic PDK", "kind": "photonics",
     "description": "gdsfactory's generic kit: 220 nm silicon on insulator, strip and rib waveguides, heaters, metal. Not a foundry's; for learning and examples."},
    {"module": "cspdk.si220", "package": "cspdk", "title": "CORNERSTONE Si 220 nm", "kind": "photonics",
     "description": "CORNERSTONE's 220 nm silicon platform (C and O band): strip and rib waveguides, grating couplers, MMIs, heaters."},
    {"module": "cspdk.si340", "package": "cspdk", "title": "CORNERSTONE Si 340 nm", "kind": "photonics",
     "description": "CORNERSTONE's 340 nm silicon platform."},
    {"module": "cspdk.si500", "package": "cspdk", "title": "CORNERSTONE Si 500 nm", "kind": "photonics",
     "description": "CORNERSTONE's 500 nm silicon platform."},
    {"module": "cspdk.sin200", "package": "cspdk", "title": "CORNERSTONE SiN 200 nm", "kind": "photonics",
     "description": "CORNERSTONE's 200 nm silicon nitride platform."},
    {"module": "cspdk.sin300", "package": "cspdk", "title": "CORNERSTONE SiN 300 nm", "kind": "photonics",
     "description": "CORNERSTONE's 300 nm silicon nitride platform."},
    {"module": "cspdk.ge_on_si", "package": "cspdk", "title": "CORNERSTONE Ge on Si", "kind": "photonics",
     "description": "CORNERSTONE's germanium-on-silicon platform for the mid infrared."},
    {"module": "cspdk.si_sus", "package": "cspdk", "title": "CORNERSTONE suspended Si", "kind": "photonics",
     "description": "CORNERSTONE's suspended silicon platform."},
    {"module": "ubcpdk", "package": "ubcpdk", "title": "SiEPIC EBeam (UBC)", "kind": "photonics",
     "description": "The SiEPIC EBeam kit of the University of British Columbia: electron-beam silicon photonics runs."},
    {"module": "qpdk", "package": "qpdk", "title": "Quantum PDK", "kind": "superconducting",
     "description": "gdsfactory's kit for superconducting quantum circuits: resonators, qubits, couplers, launchers."},
    {"module": "sky130", "package": "sky130", "title": "SkyWater 130 nm", "kind": "electronics",
     "description": "SkyWater's open 130 nm CMOS process."},
    {"module": "gf180", "package": "gf180", "title": "GlobalFoundries 180 nm MCU", "kind": "electronics",
     "description": "GlobalFoundries' open 180 nm CMOS process."},
    {"module": "ihp", "package": "ihp-gdsfactory", "title": "IHP SG13G2", "kind": "electronics",
     "description": "IHP's open 130 nm SiGe BiCMOS process."},
]

# Levels of a layer stack that are blankets over the whole wafer, not drawn in the GDS.
WAFER_LEVELS = {"substrate", "box", "clad", "cladding", "wafer", "oxide", "top_oxide", "bottom_oxide"}

# gamma's names (and lightsim's library names) of the common materials
MATERIALS = {
    "si": ("si", 3.476, "Si"), "silicon": ("si", 3.476, "Si"), "c-si": ("si", 3.476, "Si"),
    "sio2": ("sio2", 1.444, "SiO2"), "oxide": ("sio2", 1.444, "SiO2"), "silica": ("sio2", 1.444, "SiO2"),
    "sin": ("sin", 1.996, "Si3N4"), "si3n4": ("sin", 1.996, "Si3N4"), "nitride": ("sin", 1.996, "Si3N4"),
    "polysilicon": ("polysilicon", 3.48, None), "poly": ("polysilicon", 3.48, None), "ge": ("ge", 4.27, None),
    "air": ("air", 1.0, None), "vacuum": ("air", 1.0, None), "aluminum": ("al", None, None), "aluminium": ("al", None, None), "aln": ("aln", 2.12, None), "ln": ("ln", 2.21, None), "linbo3": ("ln", 2.21, None),
}


def _installed(module: str) -> bool:
    """Whether `module` is importable, without importing it (only the top-level
    package's spec is looked up, so nothing heavy runs)."""
    top, _, rest = module.partition(".")
    try:
        spec = importlib.util.find_spec(top)
    except (ImportError, ValueError):
        return False
    if spec is None:
        return False
    if not rest:
        return True
    for base in spec.submodule_search_locations or []:
        p = Path(base, *rest.split("."))
        if (p.is_dir() and (p / "__init__.py").is_file()) or p.with_suffix(".py").is_file():
            return True
    return False


def _version(package: str) -> str | None:
    try:
        return importlib.metadata.version(package)
    except importlib.metadata.PackageNotFoundError:
        return None


def list_pdks() -> dict:
    out = []
    for k in KNOWN:
        ok = _installed(k["module"])
        out.append({**k, "installed": ok, "version": _version(k["package"]) if ok else None})
    return {"python": sys.version.split()[0], "gdsfactory": _version("gdsfactory"), "pdks": out}


def load(module: str):
    """Import `module`, activate its PDK and return it."""
    m = importlib.import_module(module)
    pdk = getattr(m, "PDK", None)
    if pdk is None:
        raise ValueError(f"{module} has no PDK (a gdsfactory kit's module defines PDK)")
    pdk.activate()
    return pdk


def activate():
    """Activate the PDK that ``gamma.toml`` names (``[layout] pdk``), else gdsfactory's generic PDK."""
    from gamma_pic import manifest

    try:
        module = manifest().get("layout", {}).get("pdk")
    except RuntimeError:
        module = None
    return load(module or "gdsfactory.gpdk")


def _plain(v):
    """A JSON value for a default, or None with editable False."""
    if v is None or isinstance(v, (bool, int, float, str)):
        return v, True
    if isinstance(v, (list, tuple)) and all(isinstance(x, (bool, int, float, str)) or x is None for x in v):
        return list(v), True
    return repr(v), False


def _type_name(a) -> str:
    if a is inspect.Parameter.empty:
        return ""
    s = a if isinstance(a, str) else getattr(a, "__name__", None) or str(a)
    return s.replace("typing.", "").replace("gdsfactory.typings.", "")[:80]


def _doc(f) -> str:
    """First paragraph of a cell's documentation; a cell made with functools.partial
    has its function's, and says which arguments it fixes."""
    fixed = ""
    while isinstance(f, functools.partial):
        kw = ", ".join(f"{k}={v!r}" for k, v in f.keywords.items() if isinstance(v, (str, int, float, bool)))
        fixed = fixed or (f" ({kw})" if kw else "")
        f = f.func
    d = inspect.getdoc(f) or ""
    first = d.split("\n\n")[0].replace("\n", " ").strip()
    return (first[:300] + fixed).strip()


def _cell_info(name: str, f) -> dict:
    params = []
    try:
        sig = inspect.signature(f)
        for p in sig.parameters.values():
            if p.kind in (p.VAR_POSITIONAL, p.VAR_KEYWORD):
                continue
            if p.default is inspect.Parameter.empty:
                params.append({"name": p.name, "type": _type_name(p.annotation), "required": True})
                continue
            v, ok = _plain(p.default)
            params.append({"name": p.name, "type": _type_name(p.annotation), "default": v, **({} if ok else {"editable": False})})
    except (TypeError, ValueError):
        pass
    return {"name": name, "doc": _doc(f), "params": params}


def _layer_tuple(layer, gf) -> list[int] | None:
    """[layer, datatype] of a gdsfactory layer: an enumeration member (its own numbers,
    whatever its index in the layout), a logical layer wrapping one, a tuple or a name."""
    x = layer
    for _ in range(4):
        l, d = getattr(x, "layer", None), getattr(x, "datatype", None)
        # plain ints: a kit's layer enumeration is itself an int (its index in the layout)
        if type(l) is int and type(d) is int:
            return [l, d] if l >= 0 and d >= 0 else None
        if l is None or type(l) is int:
            break
        x = l
    if isinstance(x, (tuple, list)) and len(x) == 2:
        return [int(x[0]), int(x[1])]
    try:
        t = gf.get_layer_tuple(x)
        return [int(t[0]), int(t[1])] if t[0] >= 0 and t[1] >= 0 else None
    except Exception:
        return None


def _base_layer(layer, gf):
    """The first drawn layer of a logical or derived layer (`WG - GRA` is drawn on WG)."""
    while type(layer).__name__ == "DerivedLayer":
        layer = layer.layer1
    return _layer_tuple(layer, gf)


def _hex(c) -> str | None:
    """`#rrggbb` of a colour (pydantic Color, `#rgb`, `#rrggbb`), else None."""
    if c is None:
        return None
    try:
        h = c.as_hex() if hasattr(c, "as_hex") else str(c)
    except Exception:
        return None
    if not isinstance(h, str) or not h.startswith("#"):
        return None
    if len(h) in (4, 5):  # #rgb, #rgba
        return "#" + "".join(ch * 2 for ch in h[1:4])
    return h[:7] if len(h) >= 7 else None


def _colors(pdk, gf) -> dict:
    out = {}
    try:
        for v in pdk.layer_views.layer_views.values():
            t = _layer_tuple(v.layer, gf) if v.layer is not None else None
            c = _hex(getattr(v, "fill_color", None)) or _hex(getattr(v, "frame_color", None))
            if t and c:
                out[tuple(t)] = c
    except Exception:
        pass
    return out


def stack_of(pdk) -> dict:
    """The PDK's layer stack in gamma's form (``stack.toml``: layers and materials)."""
    import gdsfactory as gf

    colors = _colors(pdk, gf)
    layers, mats, seen = [], [], set()
    ls = pdk.layer_stack
    for name, lev in (ls.layers.items() if ls is not None else []):
        if not lev.thickness or lev.thickness <= 0:
            continue
        mat = str(lev.material or "sio2")
        key = mat.lower()
        gname, index, lib = MATERIALS.get(key, (key, None, None))
        gds = None if name.lower() in WAFER_LEVELS else _base_layer(lev.layer, gf)
        if gds is not None and gds[0] >= 999:  # gdsfactory's wafer layer
            gds = None
        layer = {"name": name, "zmin": float(lev.zmin), "thickness": float(lev.thickness), "material": gname}
        if gds is not None:
            layer["gds"] = gds
            if tuple(gds) in colors:
                layer["color"] = colors[tuple(gds)]
        if getattr(lev, "sidewall_angle", 0):
            layer["sidewall_deg"] = float(lev.sidewall_angle)
        layers.append(layer)
        if gname not in seen:
            seen.add(gname)
            m = {"name": gname}
            if index is not None:
                m["index"] = index
            if lib:
                m["lightsim"] = lib
            mats.append(m)
    # a stack that names only patterned layers gets the usual oxide around them
    if layers and not any("gds" not in l for l in layers):
        zmin = min(l["zmin"] for l in layers)
        zmax = max(l["zmin"] + l["thickness"] for l in layers)
        layers.insert(0, {"name": "box", "zmin": zmin - 2.0, "thickness": 2.0, "material": "sio2"})
        layers.append({"name": "clad", "zmin": zmin, "thickness": zmax - zmin + 1.0, "material": "sio2"})
        if "sio2" not in seen:
            mats.append({"name": "sio2", "index": 1.444, "lightsim": "SiO2"})
    return {"layer": layers, "material": mats, "wavelength_um": 1.55}


def info(module: str, pdk) -> dict:
    import gdsfactory as gf

    cells = []
    for name in sorted(pdk.cells):
        try:
            cells.append(_cell_info(name, pdk.cells[name]))
        except Exception as e:  # a broken factory still gets listed
            cells.append({"name": name, "doc": "", "params": [], "error": str(e)[:300]})
    layers = []
    try:
        for l in pdk.layers:
            t = _layer_tuple(l, gf)
            if t:
                layers.append({"name": getattr(l, "name", str(l)), "gds": t})
    except Exception:
        pass
    try:
        xs = sorted(pdk.cross_sections)
    except Exception:
        xs = []
    pkg = next((k["package"] for k in KNOWN if k["module"] == module), module.split(".")[0])
    return {"module": module, "name": pdk.name, "package": pkg, "version": _version(pkg),
            "gdsfactory": _version("gdsfactory"), "cells": cells, "layers": layers,
            "cross_sections": xs, "stack": stack_of(pdk)}


def ports_of(c) -> list[dict]:
    import gdsfactory as gf

    out = []
    for p in c.ports:
        out.append({"name": p.name, "x": float(p.center[0]), "y": float(p.center[1]), "width": float(p.width),
                    "orientation": float(p.orientation) % 360.0, "layer": _layer_tuple(p.layer, gf),
                    "type": str(getattr(p, "port_type", "") or "")})
    return out


def build(pdk, cell: str, settings: dict, gds: str) -> dict:
    if cell not in pdk.cells:
        raise ValueError(f"{pdk.name} has no cell {cell}")
    t0 = time.time()
    c = pdk.cells[cell](**(settings or {}))
    path = Path(gds)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f".{path.stem}.tmp-{os.getpid()}.gds")
    c.write_gds(tmp)
    os.replace(tmp, path)
    b = c.dbbox()
    import gdsfactory as gf

    layers = sorted({tuple(t) for t in (_layer_tuple(l, gf) for l in c.layers) if t}) if hasattr(c, "layers") else []
    return {"cell": cell, "component": c.name, "settings": settings or {}, "gds": str(path),
            "bbox": [b.left, b.bottom, b.right, b.top], "ports": ports_of(c), "layers": [list(t) for t in layers],
            "seconds": round(time.time() - t0, 3)}


class _Timeout(Exception):
    pass


def serve(module: str) -> None:
    # answers go to the real stdout; whatever the kit prints (Python or C) goes to stderr
    proto = os.fdopen(os.dup(1), "w", buffering=1)
    os.dup2(2, 1)
    sys.stdout = sys.stderr

    def reply(v):
        proto.write(json.dumps(v) + "\n")
        proto.flush()

    try:
        pdk = load(module)
    except Exception as e:
        reply({"error": f"{type(e).__name__}: {e}"})
        return
    reply({"ready": module, "name": pdk.name})
    alarm = hasattr(__import__("signal"), "SIGALRM")
    if alarm:
        import signal

        def on_alarm(*_):
            raise _Timeout()

        signal.signal(signal.SIGALRM, on_alarm)
    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            req = json.loads(line)
            op = req.get("op")
            if op == "info":
                reply(info(module, pdk))
            elif op == "stack":
                reply(stack_of(pdk))
            elif op == "build":
                if alarm:
                    signal.alarm(int(req.get("timeout", 60)))
                try:
                    reply(build(pdk, req["cell"], req.get("settings") or {}, req["gds"]))
                finally:
                    if alarm:
                        signal.alarm(0)
            else:
                reply({"error": f"unknown request {op!r}"})
        except _Timeout:
            reply({"error": f"building {req.get('cell')} took longer than {req.get('timeout', 60)} s"})
        except Exception as e:
            reply({"error": f"{type(e).__name__}: {str(e)[:2000]}"})


def main(argv: list[str]) -> int:
    if argv[:1] == ["list"]:
        print(json.dumps(list_pdks()))
        return 0
    if len(argv) == 2 and argv[0] == "serve":
        serve(argv[1])
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

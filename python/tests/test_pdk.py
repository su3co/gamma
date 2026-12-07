"""The PDK helper gamma's hub runs (gamma_pic/pdk.py), on gdsfactory's generic kit."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

gf = pytest.importorskip("gdsfactory")

HELPER = Path(__file__).resolve().parents[1] / "gamma_pic" / "pdk.py"


def test_list_needs_no_import():
    out = subprocess.run([sys.executable, str(HELPER), "list"], capture_output=True, text=True, check=True)
    v = json.loads(out.stdout)
    kits = {k["module"]: k for k in v["pdks"]}
    assert kits["gdsfactory.gpdk"]["installed"] is True
    assert kits["gdsfactory.gpdk"]["version"] == v["gdsfactory"]
    assert {"cspdk.si220", "ubcpdk", "qpdk", "sky130"} <= set(kits)
    assert all(isinstance(k["installed"], bool) for k in kits.values())


def test_serve_generic_kit(tmp_path):
    p = subprocess.Popen([sys.executable, str(HELPER), "serve", "gdsfactory.gpdk"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def ask(req):
        p.stdin.write(json.dumps(req) + "\n")
        p.stdin.flush()
        return json.loads(p.stdout.readline())

    try:
        ready = json.loads(p.stdout.readline())
        assert ready["ready"] == "gdsfactory.gpdk"
        info = ask({"op": "info"})
        cells = {c["name"]: c for c in info["cells"]}
        mmi = cells["mmi1x2"]
        assert any(x["name"] == "width_mmi" and isinstance(x["default"], float) for x in mmi["params"])
        assert info["module"] == "gdsfactory.gpdk"
        # the layer stack in gamma's form: the core drawn on 1/0, blankets without a layer
        stack = {l["name"]: l for l in info["stack"]["layer"]}
        assert stack["core"]["gds"] == [1, 0] and stack["core"]["material"] == "si"
        assert "gds" not in stack["box"]
        assert all(l["thickness"] > 0 for l in info["stack"]["layer"])
        assert {"name": "WG", "gds": [1, 0]} in info["layers"]

        b = ask({"op": "build", "cell": "mmi1x2", "settings": {}, "gds": str(tmp_path / "a.gds")})
        assert (tmp_path / "a.gds").is_file()
        assert [x["name"] for x in b["ports"]] == ["o1", "o2", "o3"]
        assert b["ports"][0]["layer"] == [1, 0]
        wide = ask({"op": "build", "cell": "mmi1x2", "settings": {"width_mmi": 6}, "gds": str(tmp_path / "b.gds")})
        assert wide["bbox"][3] - wide["bbox"][1] > b["bbox"][3] - b["bbox"][1]
        bad = ask({"op": "build", "cell": "no_such_cell", "gds": str(tmp_path / "c.gds")})
        assert "no cell no_such_cell" in bad["error"]
        assert ask({"op": "stack"}) == info["stack"]
        assert "error" in ask({"op": "nope"})
    finally:
        p.stdin.close()
        p.wait(timeout=30)


def test_build_netlist_with_the_projects_kit(tmp_path, monkeypatch):
    (tmp_path / "gamma.toml").write_text('[project]\nname = "t"\n\n[layout]\ngds = "build/top.gds"\npdk = "gdsfactory.gpdk"\n')
    (tmp_path / "layout").mkdir()
    (tmp_path / "layout" / "top.pic.yml").write_text("name: top\ninstances:\n  m:\n    component: mmi1x2\nplacements:\n  m: {x: 0, y: 0}\nports:\n  o1: m,o1\n")
    monkeypatch.setenv("GAMMA_PROJECT", str(tmp_path))
    import gamma_pic

    pdk = gamma_pic.activate_pdk()
    assert pdk.name == "generic"
    gamma_pic.build_netlist("layout/top.pic.yml")
    assert (tmp_path / "build" / "top.gds").is_file()
    ports = json.loads((tmp_path / "build" / "top.ports.json").read_text())
    assert [p["name"] for p in ports] == ["o1"]

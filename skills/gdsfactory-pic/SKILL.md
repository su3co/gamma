---
name: gdsfactory-pic
description: Design photonic layouts with gdsfactory in a gamma project — choosing a PDK (CORNERSTONE, SiEPIC EBeam, the generic kit, the quantum kit), its cells, cross-sections, routing, YAML netlists, ports — and write them where gamma's viewers read them. Use when picking a PDK or a cell, or creating or changing a layout script or netlist.
---

# Layouts with gdsfactory in gamma

- Activate the project's PDK first: `gamma_pic.activate_pdk()` activates the
  kit `gamma.toml` names (`[layout] pdk`), else gdsfactory's generic kit
  (waveguide core on layer 1/0, 220 nm silicon). `build_netlist` does it for
  you.
- End a layout script with `gamma_pic.write_layout(component)`: it writes the
  GDS and a ports file to the paths in `gamma.toml` (`[layout] gds`, `ports`)
  atomically, so the viewers never read a half-written file.
- Keep parameters as named constants at the top of the script; the person
  edits them, and the hub rebuilds on save.
- For assemblies, prefer a YAML netlist (`layout/top.pic.yml`) built with
  `gamma_pic.build_netlist("layout/top.pic.yml")`: instances, placements,
  routes (`routes: {r1: {links: {mmi,o2: s1,o1}}}`) and top-level ports. The
  MCP tools `place_component`, `route`, `expose_port` and `remove_component`
  edit it for you.
- Ports: name them o1, o2… counter-clockwise from the west (gdsfactory
  convention); simulations find their planes from them.
- Every patterned layer needs an entry in `stack.toml` (GDS layer, z range,
  material, design rules) for the 3-D view, the design-rule check and
  simulations.
- After a change: `build`, `view_render` (layout), `check`.

## Choosing a PDK and its cells

The person watches the PDKs view; show them what you pick.

1. `pdk_list`: the open kits (CORNERSTONE `cspdk.si220`, `si340`, `si500`,
   `sin200`, `sin300`, `ge_on_si`; SiEPIC EBeam `ubcpdk`; the generic kit
   `gdsfactory.gpdk`; the quantum kit `qpdk`; open CMOS `sky130`, `gf180`,
   `ihp`), which are installed and the one in use. A kit that is missing:
   ask the person, then `pdk_install` (cspdk, ubcpdk, qpdk...).
2. `pdk_cells` with a `filter` (`mmi`, `ring`, `grating`, `heater`, `pad`):
   the cells, what each is and its parameters with defaults.
3. `pdk_cell`: build one cell with settings and look at it (ports, size,
   layers, a picture). `pdk_show` opens it in the person's PDK view: do it
   when you propose a cell or compare options, and say why you chose it.
4. `pdk_use` sets `[layout] pdk` and, unless `stack: false`, writes the kit's
   layer stack as `stack.toml` (tell the person first if they made their own
   stack). Then `place_component` and `route` place the kit's cells by name
   in `layout/top.pic.yml`; the layout is rebuilt with the kit.
5. After using a kit: `check` (materials without an index, such as metals,
   need one or a lightsim name before simulating), `view_render` layout and
   3d.

Cell names, parameters and cross-sections differ between kits (CORNERSTONE's
`strip_cband` / `rib_oband`, the generic kit's `strip` / `rib`): take them
from `pdk_cells`, not from memory.

"""A generic-kit directional tap with a folded pair of heater contacts (µm)."""

import gdsfactory as gf
from gamma_pic import activate_pdk, write_layout

LENGTH = 12
GAP = 0.30
HEATER_WIDTH = 0.50


def tap():
    activate_pdk()
    c = gf.Component("trim_tap")
    optical = c << gf.components.coupler(gap=GAP, length=LENGTH, dx=8, dy=3)
    c.add_ports(optical.ports)
    # The top guide is centred one guide width and one gap above the lower.
    y = 0.5 + GAP
    film = c << gf.components.rectangle(size=(LENGTH, HEATER_WIDTH), layer="HEATER")
    film.dmove((0, y - HEATER_WIDTH / 2))
    for i, x in enumerate([0, LENGTH - 1]):
        lead = c << gf.components.rectangle(size=(1, 4), layer="HEATER")
        lead.dmove((x, y))
        pad = c << gf.components.rectangle(size=(4, 3), layer="HEATER")
        pad.dmove((x - 1.5, y + 4))
        c.add_port(f"h{i + 1}", port=pad.ports["e2"])
    return c


if __name__ == "__main__":
    write_layout(tap())

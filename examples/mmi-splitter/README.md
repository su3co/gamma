# MMI splitter

One guide launches its fundamental TE mode into a wider silicon section.
Several modes propagate there and interfere at two output tapers. Open
**Set-up** to see the silicon, the source and the three mode monitors.
In **Run**, choose `through`, Preview and CPU. In **Results**, compare the
two output S-parameters and inspect the field in the core plane.

At 1550 nm a laptop preview gave −3.13 dB in each arm, close to an equal
power split. Allow about a minute for the preview (50 s on an M1 Pro)
and several minutes for the full 3-D grid. A CPU check took 37 s and 155 s, respectively. Setup shows the estimate for
the selected device.

Gamma includes the lightsim FDTD engine, the GDS, the port profiles and
both simulation inputs. The example opens and runs without Python.
To change the taper or multimode section, edit `layout/mmi.py` and rebuild
with gdsfactory 9, lightsim and gamma-pic in the project Python environment.
The Python helper ships in the source distribution's `python/` directory.

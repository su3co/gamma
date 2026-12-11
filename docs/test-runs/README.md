# Test runs

Records of tests that need hardware or setups CI does not have (GPUs, the
macOS app, update feeds, agents). Machine-specific names are left out; GPUs
are named by model. Records from before the 0.1.0 release name the lightsim
development revisions they were run with; those revisions are not part of
lightsim's published history.

| Date | What | Record |
|---|---|---|
| 2026-11-22 | Update flow, macOS arm64 | [update-macos](2026-11-22-update-macos.md) |
| 2026-11-22 | Linux packages (x86_64, aarch64), .deb install, AppImage update flow | [linux-packages-and-update](2026-11-22-linux-packages-and-update.md) |
| 2026-11-22 | GB10: GPU vs CPU, throughput, remote run from a hub | [gpu-gb10](2026-11-22-gpu-gb10.md) |
| 2026-11-22 | RTX PRO 6000: remote run from a Mac hub through a job queue; GPU against CPU (4.4e-8) | [gpu-rtx-pro-6000](2026-11-22-gpu-rtx-pro-6000.md) |
| 2026-11-22 | Start-up time, one million polygons | [performance](2026-11-22-performance.md) |
| 2026-11-22 | Claude Code driving gamma through MCP | [agent-mcp](2026-11-22-agent-mcp.md) |
| 2026-11-23 | A project from a plain GDS through lightsim's layout layer; S-parameter files read by lightsim | [lightsim-layout-interop](2026-11-23-lightsim-layout-interop.md) |
| 2026-12-03 | Radeon 8065S (Vulkan), M4 Pro (Metal), GB10 and RTX PRO 6000 (CUDA, Vulkan, two cards): the live run and the fixture against the CPU, the MMI example on each | [gpus-cuda-vulkan-metal](2026-12-03-gpus-cuda-vulkan-metal.md) |
| 2026-12-04 | lightsim, atomsim and electronsim 0.1.0 from PyPI: gamma running them from a project's Python environment; the packages on a Radeon, an M4 Pro, RTX PRO 6000s and a GB10 | [engines-from-pypi](2026-12-04-engines-from-pypi.md) |
| 2026-12-07 | Windows 11: installer, command line, desktop app (runs, studies), update and rollback from the window and in CI | [windows](2026-12-07-windows.md) |
| 2026-12-07 | Quantum ESPRESSO on an RTX PRO 6000 from `packaging/qe-gpu`: the silicon DFT study against the CPU, a 64-atom SCF | [dft-gpu](2026-12-07-dft-gpu.md) |
| 2026-12-10 | Claude Code and OpenCode connected from outside the window: MCP over standard input and output and over HTTP, pictures, the window following the agent | [mcp-connect](2026-12-10-mcp-connect.md) |
| 2026-12-11 | An agent over MCP changes the MMI example, builds and simulates it again in one session; what it ran into | [agent-loop](2026-12-11-agent-loop.md) |

# Installing and updating gamma

> Binary packages are not published yet: build gamma from source as the
> [README](../README.md#build-from-source) describes. This page describes the
> packages and updates as they will work once releases are signed and published.

gamma has two parts in one package: the desktop app (window) and the `gamma`
program (hub, CLI, MCP server, simulation worker). The app starts the hub
itself; the program is also on your PATH for the terminal and for agents.

## macOS (Apple silicon, macOS 13 or later)

1. Open `gamma_<version>_aarch64.dmg` and drag gamma to Applications.
2. Start gamma. The `gamma` program is inside the app; for the terminal:

   ```bash
   sudo ln -sf /Applications/gamma.app/Contents/MacOS/gamma /usr/local/bin/gamma
   ```

**Updates**: the first time gamma opens it asks how it should update:
install updates automatically (a new version installs in the background and
starts the next time you open gamma), tell you when there is one, or not
check at all. It checks at start-up and every six hours. Settings → Updates
changes the choice: channel stable or beta, check automatically, install
automatically, Check now. Every update is an archive signed with SU3 Labs' update key; gamma refuses
one whose signature does not verify. Before installing, gamma keeps a copy of
the current version; a new version that fails to start twice in a row is
replaced by the kept one at the next launch, and Settings offers "Go back to
<version>" by hand.

On a Mac that serves gamma to other devices
([README](../README.md#gamma-on-your-other-devices)) the window may never
open; a timer can run
`/Applications/gamma.app/Contents/MacOS/gamma-app --auto-update`, which
installs an update only if automatic installs are on in the settings (the
hub, run with `--service`, then restarts on the new version once nothing
runs).

macOS has no NVIDIA GPUs: simulations run on the CPU engine or on remote GPU
hosts ([remote.md](remote.md)).

## Linux (x86_64 and aarch64)

### AppImage (any distribution, updates itself)

```bash
chmod +x gamma_<version>_amd64.AppImage
./gamma_<version>_amd64.AppImage
```

The AppImage updates itself like the macOS app (signed archives, channels,
rollback). Needs WebKitGTK 4.1 (present on current desktop distributions).

### Debian and Ubuntu (apt)

```bash
sudo apt install ./gamma_<version>_amd64.deb        # or arm64
```

With the gamma apt repository configured, `apt upgrade` keeps it current:

```bash
curl -fsSL <repository>/gamma.gpg | sudo tee /usr/share/keyrings/gamma.gpg >/dev/null
echo "deb [signed-by=/usr/share/keyrings/gamma.gpg] <repository>/apt stable main" | sudo tee /etc/apt/sources.list.d/gamma.list
sudo apt update && sudo apt install gamma
```

### Fedora, RHEL, openSUSE (dnf, zypper)

```bash
sudo dnf install ./gamma-<version>-1.x86_64.rpm      # or aarch64
```

Repository: a `/etc/yum.repos.d/gamma.repo` with `baseurl=<repository>/rpm`,
`gpgcheck=1` and `gpgkey=<repository>/gamma.gpg`.

A package installed by apt or dnf does not replace itself: the app reports
that the package manager handles updates.

`<repository>` is the address the release is published at (not yet chosen;
see [release.md](release.md)).

## Windows (x86_64, Windows 10 and 11)

1. Run `gamma_<version>_x64-setup.exe`. It installs gamma for your user, without
   administrator rights, into `%LOCALAPPDATA%\gamma`, puts that folder on your
   PATH (for new terminals, so `gamma` works there and for agents) and adds gamma
   to Settings → Apps, whose uninstaller removes both. The installer is not
   code-signed yet: Windows SmartScreen says "Windows protected your PC";
   choose More info, then Run anyway.
2. For project scripts and the engines, install [Python](https://www.python.org/downloads/windows/)
   and, in the project's environment, `pip install gdsfactory lightsim atomsim electronsim`.
   gdsfactory reads layouts through KLayout, which needs Microsoft's Visual C++
   runtime: on a Windows that does not have it yet, `import gdsfactory` fails
   with "DLL load failed"; install it from
   [Microsoft](https://aka.ms/vs/17/release/vc_redist.x64.exe).
3. `interpreter = "python3"` in `gamma.toml`, the default, means `python` on
   Windows, the name Python's installer puts on PATH; or name the environment's
   interpreter, `.venv/Scripts/python.exe`.

Updates work as on macOS: signed installers, channels and rollback. An update
runs the new version's installer, which closes gamma first, the hub included
(a simulation running in it stops), and starts gamma again when it is done.

### GPUs

Every build of gamma runs simulations on the GPU of the machine it is on
through Vulkan (AMD, Intel and NVIDIA GPUs: `vulkan:0`) or Metal (Apple
GPUs: `metal:0`). Nothing has to be installed for it beyond the GPU's own
driver: the Vulkan loader is opened at run time, and a machine without a GPU
runs on the CPU.

On Windows simulations run on the CPU or, through Vulkan, on the GPU (the
Vulkan path has not been run on a Windows GPU yet). The Linux packages also
contain NVIDIA's own interface (`cuda:0`, and
several cards for one run with `cuda:0,1`). It loads the NVIDIA driver at
run time (CUDA 13, driver 580 or newer). A card it lists is not listed a
second time through Vulkan.

`gamma worker info` lists the devices a machine has, and the set-up view
gives the estimated time of a simulation on each.

## GPU servers without a desktop

Copy the headless program (`gamma-linux-x86_64-cuda` or
`gamma-linux-aarch64-cuda` from the release) to the server with
`gamma remote install` from your computer ([remote.md](remote.md)), or put it
anywhere on the server's PATH.

## From source

Requirements: Rust 1.99.1, Node.js 20+, git; on Linux the WebKitGTK 4.1 and
GTK 3 development packages; for NVIDIA GPUs CUDA 13 headers.

```bash
git clone https://github.com/su3co/gamma && cd gamma
cargo build --release -p gamma-cli                 # the gamma program (CPU, GPUs through Vulkan and Metal)
scripts/build-cuda.sh                              # the same with CUDA (Linux)
scripts/package.sh                                 # the desktop app and installers for this platform
packaging/linux/build.sh                           # Linux packages in a container (Docker)
```

## Privacy

gamma sends nothing anywhere by itself except update checks, which can be
turned off. The hub listens on 127.0.0.1 only and requires a token that only
your user can read. Agents use your own credentials; remote hosts use your
own SSH keys.

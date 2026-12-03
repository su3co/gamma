//! Devices a simulation can run on, and throughput used for time estimates.

use serde::{Deserialize, Serialize};

/// The interface a GPU without CUDA is reached through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuApi {
    /// AMD, Intel and NVIDIA GPUs (Linux, Windows).
    Vulkan,
    /// Apple GPUs.
    Metal,
}

impl GpuApi {
    pub fn name(self) -> &'static str {
        match self {
            GpuApi::Vulkan => "vulkan",
            GpuApi::Metal => "metal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Device {
    Cpu,
    /// One or several NVIDIA GPUs of this machine.
    Cuda {
        gpus: Vec<usize>,
    },
    /// One GPU of this machine through Vulkan or Metal (`vulkan:0`, `metal:0`).
    Portable {
        api: GpuApi,
        gpu: usize,
    },
}

impl Device {
    pub fn parse(s: &str) -> anyhow::Result<Device> {
        let s = s.trim();
        if s == "cpu" {
            return Ok(Device::Cpu);
        }
        if let Some(rest) = s.strip_prefix("cuda") {
            let rest = rest.trim_start_matches(':');
            if rest.is_empty() {
                return Ok(Device::Cuda { gpus: vec![0] });
            }
            if rest == "all" {
                let n = cuda_count();
                if n == 0 {
                    anyhow::bail!("no CUDA GPUs on this machine (or gamma was built without CUDA)");
                }
                return Ok(Device::Cuda {
                    gpus: (0..n).collect(),
                });
            }
            let v: Result<Vec<usize>, _> =
                rest.split(',').map(|x| x.trim().parse::<usize>()).collect();
            return Ok(Device::Cuda {
                gpus: v.map_err(|_| anyhow::anyhow!("bad GPU list in '{s}'"))?,
            });
        }
        for api in [GpuApi::Vulkan, GpuApi::Metal] {
            if let Some(rest) = s.strip_prefix(api.name()) {
                let rest = rest.trim_start_matches(':');
                let gpu = if rest.is_empty() {
                    0
                } else {
                    rest.parse::<usize>().map_err(|_| {
                        anyhow::anyhow!("bad GPU number in '{s}' (one GPU: {}:0)", api.name())
                    })?
                };
                return Ok(Device::Portable { api, gpu });
            }
        }
        anyhow::bail!(
            "unknown device '{s}': use cpu, cuda, cuda:0, cuda:0,1, cuda:all, vulkan:0 or metal:0"
        )
    }

    pub fn label(&self) -> String {
        match self {
            Device::Cpu => "cpu".into(),
            Device::Cuda { gpus } => format!(
                "cuda:{}",
                gpus.iter()
                    .map(|g| g.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Device::Portable { api, gpu } => format!("{}:{gpu}", api.name()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceInfo {
    /// `cpu`, `cuda:0`, ...
    pub id: String,
    pub name: String,
    /// Memory available to a run, bytes (system memory for the CPU).
    pub memory: Option<u64>,
    pub threads: Option<usize>,
    /// Typical throughput, cell updates per second (default table or measured).
    pub throughput: f64,
}

impl DeviceInfo {
    /// The name the measured throughput of the device is kept under: its
    /// name, and for a GPU reached through Vulkan or Metal the interface too
    /// (the CPU and the GPU of a Mac share a name, and a card NVIDIA's own
    /// interface also reaches runs at another speed through Vulkan).
    pub fn throughput_key(&self) -> String {
        match self.id.split(':').next() {
            Some(api @ ("vulkan" | "metal")) => format!("{api} {}", self.name),
            _ => self.name.clone(),
        }
    }
}

pub fn cuda_count() -> usize {
    #[cfg(feature = "cuda")]
    {
        lightsim_cuda::device_count().unwrap_or(0)
    }
    #[cfg(not(feature = "cuda"))]
    {
        0
    }
}

/// The GPUs of this machine that Vulkan or Metal reach: `(id, name)`, in the
/// order `vulkan:N` and `metal:N` count them. A software rasteriser is not
/// a GPU and is left out (its number can still be named).
pub fn portable_gpus() -> Vec<(String, String)> {
    #[cfg(feature = "wgpu")]
    {
        lightsim_wgpu::gpu::all_devices()
            .into_iter()
            .filter(|d| d.kind != "CPU")
            .map(|d| (d.id(), d.name))
            .collect()
    }
    #[cfg(not(feature = "wgpu"))]
    {
        vec![]
    }
}

#[cfg(feature = "cuda")]
fn cuda_info(i: usize) -> (String, Option<u64>) {
    match cuda_core::CudaContext::new(i) {
        Ok(ctx) => (ctx.name().unwrap_or_else(|_| format!("GPU {i}")), None),
        Err(_) => (format!("GPU {i}"), None),
    }
}

/// Default single-precision throughput (cell updates per second) for a
/// device name, from lightsim's benchmarks of a vacuum box with absorbing
/// boundaries; dielectric structures and monitors cost 10-40 % more. The
/// Vulkan and Metal entries are the MMI example (4.6 million cells) on an
/// integrated Radeon 8065S and on an M4 Pro. A finished run replaces the
/// default with what it measured.
pub fn default_throughput(name: &str, threads: usize) -> f64 {
    let n = name.to_ascii_lowercase();
    if n.contains("rtx pro 6000") {
        18e9
    } else if n.contains("gb10") {
        1.8e9
    } else if n.contains("h100") || n.contains("h200") || n.contains("b200") {
        20e9
    } else if n.contains("a100") {
        12e9
    } else if n.contains("rtx") || n.contains("geforce") || n.contains("nvidia") {
        6e9
    } else if n.contains("radeon") {
        2.7e9
    } else if n.contains("apple") {
        1.3e9
    } else if threads == 0 {
        // a GPU of another make
        1e9
    } else {
        // CPU: about 14 Mcells/s per core on recent cores
        14e6 * threads.max(1) as f64
    }
}

pub fn total_memory() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = s.lines().find(|l| l.starts_with("MemTotal:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

pub fn cpu_name() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = std::fs::read_to_string("/proc/cpuinfo") {
            if let Some(l) = s.lines().find(|l| l.starts_with("model name")) {
                if let Some((_, v)) = l.split_once(':') {
                    return v.trim().to_string();
                }
            }
        }
    }
    format!("{} CPU", std::env::consts::ARCH)
}

/// Devices of this machine.
pub fn local_devices() -> Vec<DeviceInfo> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    #[allow(unused_mut)]
    let mut out = vec![DeviceInfo {
        id: "cpu".into(),
        name: cpu_name(),
        memory: total_memory(),
        threads: Some(threads),
        throughput: default_throughput("cpu", threads),
    }];
    #[cfg(feature = "cuda")]
    for i in 0..cuda_count() {
        let (name, mem) = cuda_info(i);
        let tp = default_throughput(&name, 0);
        out.push(DeviceInfo {
            id: format!("cuda:{i}"),
            name,
            memory: mem,
            threads: None,
            throughput: tp,
        });
    }
    // a card CUDA lists is not listed a second time through Vulkan
    let cuda = out.iter().any(|d| d.id.starts_with("cuda"));
    for (id, name) in portable_gpus() {
        if cuda && name.to_ascii_lowercase().contains("nvidia") {
            continue;
        }
        let tp = default_throughput(&name, 0);
        out.push(DeviceInfo {
            id,
            name,
            memory: None,
            threads: None,
            throughput: tp,
        });
    }
    out
}

pub fn precision() -> &'static str {
    if lightsim_core::REAL_IS_F64 {
        "f64"
    } else {
        "f32"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse() {
        assert_eq!(Device::parse("cpu").unwrap(), Device::Cpu);
        assert_eq!(
            Device::parse("cuda:0,1").unwrap(),
            Device::Cuda { gpus: vec![0, 1] }
        );
        assert_eq!(Device::parse("cuda").unwrap().label(), "cuda:0");
        assert_eq!(
            Device::parse("metal:0").unwrap(),
            Device::Portable {
                api: GpuApi::Metal,
                gpu: 0
            }
        );
        assert_eq!(Device::parse("vulkan").unwrap().label(), "vulkan:0");
        assert_eq!(Device::parse("vulkan:2").unwrap().label(), "vulkan:2");
        assert!(Device::parse("vulkan:0,1").is_err());
        assert!(Device::parse("tpu").is_err());
        // the CPU and the GPU of a Mac share a name: their measured speeds are kept apart
        let named = |id: &str| DeviceInfo {
            id: id.into(),
            name: "Apple M4 Pro".into(),
            memory: None,
            threads: None,
            throughput: 0.0,
        };
        assert_eq!(named("cpu").throughput_key(), "Apple M4 Pro");
        assert_eq!(named("metal:0").throughput_key(), "metal Apple M4 Pro");
        assert_eq!(named("cuda:1").throughput_key(), "Apple M4 Pro");
        assert!(!local_devices().is_empty());
    }
}

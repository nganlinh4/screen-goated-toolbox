//! Automatic hardware backend selection for the local visual grounder.
//!
//! Empirically measured on Windows x64:
//! - Discrete Vulkan GPUs (`VRAM >= 3 GiB`): `1600w` @ ~215-240 ms (95% acc).
//! - Weak integrated GPUs (e.g. desktop 2-4 core Intel UHD/Graphics): 6-10 s on
//!   Vulkan vs 2.3-3.0 s on CPU, so integrated GPUs default to CPU (`-ngl 0`).
//! - Low-RAM hosts (`< 6 GiB` physical RAM): not used at all, so UIA+OCR stays
//!   responsive without paging.

use std::time::Duration;

use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const MIN_TOTAL_RAM_MIB: u64 = 6_000;
const MIN_DISCRETE_VRAM_MIB: u64 = 3_500;
const MIN_DISCRETE_FREE_VRAM_MIB: u64 = 2_200;

/// The accelerator `llama-server.exe` is launched on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Backend {
    Vulkan { device: String, name: String },
    Cpu { threads: usize },
}

impl Backend {
    /// The longest side of a picture that is answered in good time.
    pub(super) fn longest_side(&self) -> i32 {
        match self {
            Self::Vulkan { .. } => 1600,
            Self::Cpu { .. } => 1280,
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Self::Vulkan { device, name } => format!("{device} ({name})"),
            Self::Cpu { threads } => format!("CPU ({threads}t)"),
        }
    }

    /// How long all questions about one thing may take together: about two
    /// answers.
    pub(super) fn patience(&self) -> Duration {
        match self {
            Self::Vulkan { .. } => Duration::from_millis(2500),
            Self::Cpu { .. } => Duration::from_millis(6000),
        }
    }

    /// Whoever takes longer for one answer hangs.
    pub(super) fn hangs_after(&self) -> Duration {
        match self {
            Self::Vulkan { .. } => Duration::from_secs(8),
            Self::Cpu { .. } => Duration::from_secs(15),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VulkanDevice {
    id: String,
    name: String,
    total_mib: u64,
    free_mib: u64,
}

/// The fastest backend of this PC among the devices the server listed.
pub(super) fn select(device_list: &str) -> Backend {
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    select_backend(&parse_device_list(device_list), cores)
}

fn select_backend(devices: &[VulkanDevice], logical_cores: usize) -> Backend {
    devices
        .iter()
        .filter(|dev| is_discrete_gpu(&dev.name))
        .filter(|dev| {
            dev.total_mib >= MIN_DISCRETE_VRAM_MIB && dev.free_mib >= MIN_DISCRETE_FREE_VRAM_MIB
        })
        .max_by_key(|dev| dev.free_mib)
        .map_or(
            Backend::Cpu {
                threads: logical_cores.clamp(2, 8),
            },
            |best| Backend::Vulkan {
                device: best.id.clone(),
                name: best.name.clone(),
            },
        )
}

fn parse_device_list(text: &str) -> Vec<VulkanDevice> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((id, rest)) = trimmed.split_once(':') else {
            continue;
        };
        if !id.starts_with("Vulkan") {
            continue;
        }
        let rest = rest.trim();
        let Some(open) = rest.rfind('(') else {
            continue;
        };
        let name = rest[..open].trim().to_string();
        let mem = rest[open + 1..].trim_end_matches(')');
        let mut parts = mem.split(',');
        let total_mib = parts.next().and_then(parse_mib).unwrap_or(0);
        let free_mib = parts.next().and_then(parse_mib).unwrap_or(total_mib);
        devices.push(VulkanDevice {
            id: id.to_string(),
            name,
            total_mib,
            free_mib,
        });
    }
    devices
}

fn parse_mib(text: &str) -> Option<u64> {
    text.split_whitespace().next()?.parse::<u64>().ok()
}

/// Distinguish discrete GPUs from integrated adapters whose shared memory and
/// low shader count run slower than x64 AVX2 CPU inference for 0.8B ViT.
fn is_discrete_gpu(name: &str) -> bool {
    let plain = name.to_ascii_lowercase();
    let plain = plain.replace("(tm)", " ").replace("(r)", " ");
    let words: Vec<&str> = plain.split_whitespace().collect();
    let after = |word: &str| {
        let at = words.iter().position(|it| *it == word)?;
        words.get(at + 1).copied()
    };
    if ["nvidia", "geforce", "quadro", "rtx", "gtx"]
        .iter()
        .any(|brand| words.contains(brand))
    {
        return true;
    }
    if let Some(series) = after("radeon") {
        // The small Vega numbers count the few units inside a processor.
        let is_built_in = after("vega")
            .and_then(|units| units.parse::<u32>().ok())
            .is_some_and(|units| units < 20);
        return matches!(series, "rx" | "pro" | "vii" | "ai") && !is_built_in;
    }
    let model = match after("arc") {
        Some("pro") => after("pro"),
        model => model,
    };
    // The B3 models and the plain numbers are built into processors.
    model.is_some_and(|model| {
        let starts = |letter: char, digits: &[char]| {
            model
                .strip_prefix(letter)
                .is_some_and(|number| number.starts_with(digits))
        };
        starts('a', &['3', '4', '5', '6', '7']) || starts('b', &['5', '6', '7'])
    })
}

/// Without this much the PC would only start to swap.
pub(super) fn has_enough_memory() -> bool {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let is_known = unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok();
    !is_known || status.ullTotalPhys / (1024 * 1024) >= MIN_TOTAL_RAM_MIB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_discrete_rtx_over_intel_igpu() {
        let raw = "\
Available devices:
  Vulkan0: NVIDIA GeForce RTX 5060 Ti (16050 MiB, 15282 MiB free)
  Vulkan1: Intel(R) Graphics (18315 MiB, 17547 MiB free)
";
        let devs = parse_device_list(raw);
        assert_eq!(devs.len(), 2);
        assert_eq!(
            select_backend(&devs, 10),
            Backend::Vulkan {
                device: "Vulkan0".to_string(),
                name: "NVIDIA GeForce RTX 5060 Ti".to_string(),
            }
        );
    }

    #[test]
    fn falls_back_to_cpu_without_a_usable_card() {
        let raw = "  Vulkan0: Intel(R) UHD Graphics 770 (8192 MiB, 7800 MiB free)\n";
        let cpu = Backend::Cpu { threads: 8 };
        assert_eq!(select_backend(&parse_device_list(raw), 8), cpu);
        assert_eq!(select_backend(&[], 32), cpu);
    }

    #[test]
    fn trademark_signs_do_not_hide_a_card_nor_make_one() {
        for card in [
            "Intel(R) Arc(TM) A770 Graphics",
            "Intel(R) Arc(TM) B580 Graphics",
            "Intel(R) Arc(TM) Pro B60 Graphics",
            "AMD Radeon(TM) RX 7900 XTX",
            "AMD Radeon PRO W7900",
            "Quadro P4000",
        ] {
            assert!(is_discrete_gpu(card), "{card}");
        }
        for built_in in [
            "Intel(R) Arc(TM) Graphics",
            "Intel(R) Arc(TM) 140V GPU (16GB)",
            "Intel(R) Arc(TM) B390 GPU",
            "Intel(R) Iris(R) Xe Graphics",
            "AMD Radeon(TM) Graphics",
            "AMD Radeon 780M Graphics",
            "AMD Radeon(TM) RX Vega 11 Graphics",
        ] {
            assert!(!is_discrete_gpu(built_in), "{built_in}");
        }
    }
}

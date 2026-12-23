//! Which official build fits this machine (local-models.md section 13E.4): a pure table over the facts of `detect`. Each choice carries
//! the reason the page shows; a machine that lacks a driver or a loader gets the sentence that says what to install, and KAgent installs
//! nothing.

use serde::Serialize;

use super::detect::Facts;
use super::Backend;

/// The build to fetch and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub backend: Backend,
    pub why: String,
}

pub const NO_DRIVER: &str = "this machine has an NVIDIA card but its driver does not answer (nvidia-smi): install the NVIDIA driver from your distribution, then press Refresh. KAgent installs nothing.";
pub const NO_LOADER: &str = "the Vulkan build needs the Vulkan loader: install your distribution's Vulkan loader (libvulkan1 or vulkan-loader), then press Refresh. KAgent installs nothing.";

fn vulkan(f: &Facts, why: String) -> Result<Choice, String> {
    if f.vulkan_loader {
        Ok(Choice { backend: Backend::Vulkan, why })
    } else {
        Err(NO_LOADER.into())
    }
}

/// The build for `f`, or the sentence that says why the setup cannot go on.
pub fn choose(f: &Facts) -> Result<Choice, String> {
    if f.arch != "x86_64" {
        return Err(format!("KAgent sets up llama.cpp on x86_64 only for now; this machine is {}", f.arch.chars().take(40).collect::<String>()));
    }
    if let Some(d) = &f.nvidia {
        let (major, minor) = d.cuda;
        let shown = format!("{major}.{minor}");
        return if (major, minor) >= (13, 5) {
            Ok(Choice { backend: Backend::Cuda135, why: format!("NVIDIA driver {} supports CUDA {shown}", d.version) })
        } else if (major, minor) >= (12, 8) {
            Ok(Choice { backend: Backend::Cuda128, why: format!("NVIDIA driver {} supports CUDA {shown}, older than 13.5: the CUDA 12.8 build", d.version) })
        } else {
            vulkan(f, format!("NVIDIA driver {} supports CUDA {shown} only, older than 12.8: the Vulkan build", d.version))
        };
    }
    if f.nvidia_card {
        return Err(NO_DRIVER.into());
    }
    if f.amd_card {
        return vulkan(f, "an AMD card: the Vulkan build (ROCm is not offered)".into());
    }
    Ok(Choice { backend: Backend::Cpu, why: "no graphics card was found: the CPU build".into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::platform::gpu::NvidiaDriver;

    fn nvidia(cuda: (u32, u32), loader: bool) -> Facts {
        Facts { arch: "x86_64".into(), nvidia: Some(NvidiaDriver { version: "580.196.07".into(), cuda }), nvidia_card: true, vulkan_loader: loader, tar: true, ..Default::default() }
    }

    #[test]
    fn the_table_of_section_13e4() {
        let pick = |f: &Facts| choose(f).map(|c| c.backend);
        // This PC: driver 580.196.07, CUDA 13.0 (recorded).
        assert_eq!(pick(&nvidia((13, 0), true)), Ok(Backend::Cuda128));
        assert_eq!(pick(&nvidia((13, 5), false)), Ok(Backend::Cuda135));
        assert_eq!(pick(&nvidia((14, 0), false)), Ok(Backend::Cuda135));
        assert_eq!(pick(&nvidia((12, 8), false)), Ok(Backend::Cuda128));
        assert_eq!(pick(&nvidia((12, 4), true)), Ok(Backend::Vulkan));
        assert_eq!(pick(&nvidia((12, 4), false)), Err(NO_LOADER.into()));
        let card_no_driver = Facts { arch: "x86_64".into(), nvidia_card: true, vulkan_loader: true, ..Default::default() };
        assert_eq!(pick(&card_no_driver), Err(NO_DRIVER.into()));
        let amd = Facts { arch: "x86_64".into(), amd_card: true, vulkan_loader: true, ..Default::default() };
        assert_eq!(pick(&amd), Ok(Backend::Vulkan));
        assert_eq!(pick(&Facts { vulkan_loader: false, ..amd.clone() }), Err(NO_LOADER.into()));
        let both = Facts { amd_card: true, ..nvidia((13, 0), true) };
        assert_eq!(pick(&both), Ok(Backend::Cuda128), "NVIDIA is decided first");
        assert_eq!(pick(&Facts { arch: "x86_64".into(), ..Default::default() }), Ok(Backend::Cpu));
        let arm = Facts { arch: "aarch64".into(), ..nvidia((13, 5), true) };
        assert!(choose(&arm).unwrap_err().contains("x86_64 only"));
    }

    #[test]
    fn each_choice_says_why() {
        let c = choose(&nvidia((13, 0), true)).unwrap();
        assert_eq!(c.why, "NVIDIA driver 580.196.07 supports CUDA 13.0, older than 13.5: the CUDA 12.8 build");
        assert!(choose(&nvidia((12, 4), true)).unwrap().why.contains("older than 12.8"));
    }
}

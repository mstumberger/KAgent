//! The shipped default build (local-models.md section 13F.5): b13435, the build measured on the owner's machine. The sizes and SHA-256
//! are GitHub's `size` and `digest` of the release API on 2026-12-23 (`plans/facts-llama-releases.md` section 1a). They pass the same
//! checks as an answer of the API, and the names are built, not written here.

use super::release::{self, Asset, Part};
use super::Backend;

/// The default build.
pub const PINNED: &str = "b13435";

/// The size and the SHA-256 of one archive of the pinned build.
struct Pin {
    backend: Backend,
    part: Part,
    size: u64,
    sha256: &'static str,
}

const B13435: [Pin; 6] = [
    Pin { backend: Backend::Cpu, part: Part::Main, size: 24_713_351, sha256: "019514439e3397a7c83686c3529132bfe75787e6fd9893214a1416b84763f045" },
    Pin { backend: Backend::Vulkan, part: Part::Main, size: 29_285_949, sha256: "ee501b9984abf969c13f98bf05b71046f8d15020fcf7049af11bc17769afc2e4" },
    Pin { backend: Backend::Cuda128, part: Part::Main, size: 243_208_307, sha256: "1d675766960981da835b23a5ef0031a2d86992b3782572a0123f34157f18ac52" },
    Pin { backend: Backend::Cuda128, part: Part::Cudart, size: 594_379_621, sha256: "9c1068ed3402dffdea1e91656ca65b4f4d7be9360702275b5cba1a6337479eea" },
    Pin { backend: Backend::Cuda135, part: Part::Main, size: 228_009_079, sha256: "8755bb668d6e8f8fe3141f01e180444a687abb9b1d3802d75af5d007a723febc" },
    Pin { backend: Backend::Cuda135, part: Part::Cudart, size: 444_078_983, sha256: "77988467ba0ba1c60b68324573c7b355f0cf35bcc47bd3b22989c5a29b612e56" },
];

/// The pinned archives of `tag` for `backend` (addresses on `files`), or `None` when `tag` is not the pinned build.
pub fn pinned(tag: &str, backend: Backend, files: &str) -> Option<Vec<Asset>> {
    if tag != PINNED {
        return None;
    }
    release::parts(backend)
        .iter()
        .map(|part| {
            let pin = B13435.iter().find(|p| p.backend == backend && p.part == *part)?;
            let name = release::asset_name(tag, backend, *part)?;
            let url = release::download_url(files, tag, &name);
            release::checked(name, pin.size, &format!("sha256:{}", pin.sha256), url).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pinned_archive_has_its_built_name_size_and_digest() {
        let cuda = pinned(PINNED, Backend::Cuda128, release::FILES).unwrap();
        assert_eq!(cuda.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz", "cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz"]);
        assert_eq!((cuda[0].size, cuda[0].sha256.as_str()), (243_208_307, "1d675766960981da835b23a5ef0031a2d86992b3782572a0123f34157f18ac52"));
        assert_eq!(cuda[0].url, "https://github.com/ggml-org/llama.cpp/releases/download/b13435/llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz");
        for b in Backend::ALL {
            let assets = pinned(PINNED, b, release::FILES).unwrap();
            assert_eq!(assets.len(), release::parts(b).len(), "{b:?}");
        }
        assert_eq!(pinned(PINNED, Backend::Vulkan, release::FILES).unwrap()[0].name, "llama-b13435-bin-ubuntu-vulkan-x64.tar.gz");
        assert_eq!(pinned(PINNED, Backend::Cpu, release::FILES).unwrap()[0].name, "llama-b13435-bin-ubuntu-x64.tar.gz");
        assert_eq!(pinned("b13638", Backend::Cuda128, release::FILES), None, "only the pinned build is in the table");
    }
}

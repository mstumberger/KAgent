//! What is downloaded and how it is checked (ocr.md section 10.3): names, sizes and SHA-256 sums, recorded on 2026-11-29. Never content.

/// A file with its size and SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

impl Pin {
    pub fn new(name: &str, size: u64, sha256: &str) -> Self {
        Self { name: name.into(), size, sha256: sha256.into() }
    }
}

/// Everything that is downloaded and how it is checked. `real()` is the shipped table; a test builds its own with small files.
#[derive(Debug, Clone)]
pub struct Pins {
    pub lit_url: String,
    /// What `lit --version` must print after `lit `.
    pub lit_version: String,
    pub tarball: Pin,
    pub model_files: Vec<Pin>,
    pub tessdata_url: String,
    pub tessdata: Vec<Pin>,
    /// Where the full licence is read before the package is on disk (ocr.md section 11.5).
    pub licence_url: String,
}

impl Pins {
    pub fn real() -> Self {
        let own = |t: &[(&str, u64, &str)]| t.iter().map(|(n, s, h)| Pin::new(n, *s, h)).collect::<Vec<_>>();
        Self { lit_url: LIT_URL.into(), lit_version: LIT_VERSION.into(), tarball: Pin::new(LIT_TARBALL.0, LIT_TARBALL.1, LIT_TARBALL.2), model_files: own(MODEL_FILES), tessdata_url: TESSDATA_URL.into(), tessdata: own(TESSDATA), licence_url: LICENCE_URL.into() }
    }
}

/// The helper program: a release tarball of LiteParse (Apache-2.0).
pub const LIT_URL: &str = "https://github.com/run-llama/liteparse/releases/download/crates-v2.21.4/lit-linux-x64.tar.gz";
pub const LIT_TARBALL: (&str, u64, &str) = ("lit-linux-x64.tar.gz", 13_591_670, "ecee4b7866862669df458a35836285741a3eea77dedaefe669c345ca23bde67f");
pub const LIT_VERSION: &str = "2.21.4";

/// The package `lit models pull` installs, and its folder name under `LITEPARSE_MODEL_DIR`.
pub const MODEL_NAME: &str = "ocria-nano";
pub const MODEL_SPEC: &str = "ocria-nano@1.0.0";
pub const MODEL_PAGE: &str = "https://huggingface.co/llamaindex/OCRia-nano-1";
/// The licence file of the model: the one address of the Hub the OCR client may fetch (`hub/hosts.rs`).
pub const LICENCE_URL: &str = "https://huggingface.co/llamaindex/OCRia-nano-1/resolve/main/LICENSE";

pub const MODEL_FILES: &[(&str, u64, &str)] = &[
    ("det.meta.json", 17, "ada6b3c5de0800eb43fa81dbec714d47cd2a712a22952ef23cf38c805b27350e"),
    ("det.onnx", 347_580, "70ea641d74c4d7d3acb734002cc1507350d8350ad44aeedc6f8ac6017dbcff7a"),
    ("LICENSE", 18_383, "f1cee1fc810a9ba0553df347ca1238eb43efb4c9c87f590a8b17a06af6dcfd46"),
    ("manifest.json", 65, "60671d4fa7fae946d76bb8679c69b1377f2a6e165c66ffe8b6e25100c667346e"),
    ("rec_cjk.charset.json", 43_274, "0e48eca81c1c0afa5a3e081fdf5fcbdc669e746e7e0a7f264e85ac76c496035b"),
    ("rec_cjk.onnx", 5_077_778, "ad7154b54a549dbfead48dd49142bcc76ee168cb0cd874f6efacab543f0b9262"),
    ("rec_latin.charset.json", 4_933, "d386eea5691a4f3d9e40f48a3979cf859caf626c3ec43214c7911a713e1f4ed0"),
    ("rec_latin.onnx", 943_530, "7ac8f6815b4b127f244c14f86c51f65224c82e022c1ee71f867f2be955be4da4"),
    ("rec_rtl.charset.json", 1_876, "8ad9b8f6c1bdc17b42a2351948e84a73c487f5bed7f783bc5e8474efad126a80"),
    ("rec_rtl.meta.json", 20, "31fd2893cc4d48ec50b4b21a1f113f527ae9a4ac1b3ea395b0cc5969f56d46b5"),
    ("rec_rtl.onnx", 2_842_451, "9ccee36bb07b81ef310c6b50e707adabe8c6b92caea61105213686ea8977f4cf"),
    ("rec_world.charset.json", 11_602, "ebfd39142cec3f267eda2b81b42966ac9b0f73841a52285770f4db40a016d689"),
    ("rec_world.onnx", 3_913_987, "c57d01a945d741886d356bdedc636f0572d0810c6a7c2f26dbb9ce0466b92220"),
    ("router.onnx", 159_029, "daccb2e3ce3891b7cb95037ada3861e05fd288d7678d2a1e662d9483e04dd361"),
    ("runtime/libonnxruntime.so", 29_345_384, "a96f132e5eb5ca04e23a7d2fc1078fb95aa591e8d71d0f237702ece3a1e0f4ea"),
    ("tablenet.onnx", 17_182_635, "3b913866067d6e43f73a4e4c9c1eace955b7959447043cc39ea1d30e4c552a95"),
];

/// Tesseract's best language files (Apache-2.0), downloaded from tessdata_best.
pub const TESSDATA_URL: &str = "https://github.com/tesseract-ocr/tessdata_best/raw/main/";
pub const TESSDATA: &[(&str, u64, &str)] = &[
    ("eng.traineddata", 15_400_601, "8280aed0782fe27257a68ea10fe7ef324ca0f8d85bd2fd145d1c2b560bcb66ba"),
    ("slv.traineddata", 5_879_151, "199c39cc570812db5011ad7e8552c04b0784413043a8e4561d85c8ac364fba5c"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pins_have_whole_sums_and_the_package_adds_up_to_what_was_measured() {
        let pins = Pins::real();
        for p in pins.model_files.iter().chain(&pins.tessdata).chain([&pins.tarball]) {
            assert_eq!(p.sha256.len(), 64, "{}", p.name);
            assert!(p.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{}", p.name);
        }
        let total: u64 = pins.model_files.iter().map(|p| p.size).sum();
        assert!(total > 59_000_000 && total < 61_000_000, "59.9 MB as `lit models list` says: {total}");
    }
}

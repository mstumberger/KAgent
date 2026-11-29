//! What is downloaded and how it is checked (ocr.md section 10.3): names, sizes and SHA-256 sums, recorded on 2026-11-29. Never content.

pub struct Pin {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The helper program: a release tarball of LiteParse (Apache-2.0).
pub const LIT_URL: &str = "https://github.com/run-llama/liteparse/releases/download/crates-v2.21.4/lit-linux-x64.tar.gz";
pub const LIT_TARBALL: Pin = Pin { name: "lit-linux-x64.tar.gz", size: 13_591_670, sha256: "ecee4b7866862669df458a35836285741a3eea77dedaefe669c345ca23bde67f" };
pub const LIT_VERSION: &str = "2.21.4";

/// The package `lit models pull` installs, and its folder name under `LITEPARSE_MODEL_DIR`.
pub const MODEL_NAME: &str = "ocria-nano";
pub const MODEL_SPEC: &str = "ocria-nano@1.0.0";
pub const MODEL_PAGE: &str = "https://huggingface.co/llamaindex/OCRia-nano-1";

pub const MODEL_FILES: &[Pin] = &[
    Pin { name: "det.meta.json", size: 17, sha256: "ada6b3c5de0800eb43fa81dbec714d47cd2a712a22952ef23cf38c805b27350e" },
    Pin { name: "det.onnx", size: 347_580, sha256: "70ea641d74c4d7d3acb734002cc1507350d8350ad44aeedc6f8ac6017dbcff7a" },
    Pin { name: "LICENSE", size: 18_383, sha256: "f1cee1fc810a9ba0553df347ca1238eb43efb4c9c87f590a8b17a06af6dcfd46" },
    Pin { name: "manifest.json", size: 65, sha256: "60671d4fa7fae946d76bb8679c69b1377f2a6e165c66ffe8b6e25100c667346e" },
    Pin { name: "rec_cjk.charset.json", size: 43_274, sha256: "0e48eca81c1c0afa5a3e081fdf5fcbdc669e746e7e0a7f264e85ac76c496035b" },
    Pin { name: "rec_cjk.onnx", size: 5_077_778, sha256: "ad7154b54a549dbfead48dd49142bcc76ee168cb0cd874f6efacab543f0b9262" },
    Pin { name: "rec_latin.charset.json", size: 4_933, sha256: "d386eea5691a4f3d9e40f48a3979cf859caf626c3ec43214c7911a713e1f4ed0" },
    Pin { name: "rec_latin.onnx", size: 943_530, sha256: "7ac8f6815b4b127f244c14f86c51f65224c82e022c1ee71f867f2be955be4da4" },
    Pin { name: "rec_rtl.charset.json", size: 1_876, sha256: "8ad9b8f6c1bdc17b42a2351948e84a73c487f5bed7f783bc5e8474efad126a80" },
    Pin { name: "rec_rtl.meta.json", size: 20, sha256: "31fd2893cc4d48ec50b4b21a1f113f527ae9a4ac1b3ea395b0cc5969f56d46b5" },
    Pin { name: "rec_rtl.onnx", size: 2_842_451, sha256: "9ccee36bb07b81ef310c6b50e707adabe8c6b92caea61105213686ea8977f4cf" },
    Pin { name: "rec_world.charset.json", size: 11_602, sha256: "ebfd39142cec3f267eda2b81b42966ac9b0f73841a52285770f4db40a016d689" },
    Pin { name: "rec_world.onnx", size: 3_913_987, sha256: "c57d01a945d741886d356bdedc636f0572d0810c6a7c2f26dbb9ce0466b92220" },
    Pin { name: "router.onnx", size: 159_029, sha256: "daccb2e3ce3891b7cb95037ada3861e05fd288d7678d2a1e662d9483e04dd361" },
    Pin { name: "runtime/libonnxruntime.so", size: 29_345_384, sha256: "a96f132e5eb5ca04e23a7d2fc1078fb95aa591e8d71d0f237702ece3a1e0f4ea" },
    Pin { name: "tablenet.onnx", size: 17_182_635, sha256: "3b913866067d6e43f73a4e4c9c1eace955b7959447043cc39ea1d30e4c552a95" },
];

/// Tesseract's best language files (Apache-2.0), downloaded from tessdata_best.
pub const TESSDATA_URL: &str = "https://github.com/tesseract-ocr/tessdata_best/raw/main/";
pub const TESSDATA: &[Pin] = &[
    Pin { name: "eng.traineddata", size: 15_400_601, sha256: "8280aed0782fe27257a68ea10fe7ef324ca0f8d85bd2fd145d1c2b560bcb66ba" },
    Pin { name: "slv.traineddata", size: 5_879_151, sha256: "199c39cc570812db5011ad7e8552c04b0784413043a8e4561d85c8ac364fba5c" },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pins_have_whole_sums_and_the_package_adds_up_to_what_was_measured() {
        for p in MODEL_FILES.iter().chain(TESSDATA).chain([&LIT_TARBALL]) {
            assert_eq!(p.sha256.len(), 64, "{}", p.name);
            assert!(p.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "{}", p.name);
        }
        let total: u64 = MODEL_FILES.iter().map(|p| p.size).sum();
        assert!(total > 59_000_000 && total < 61_000_000, "59.9 MB as `lit models list` says: {total}");
    }
}

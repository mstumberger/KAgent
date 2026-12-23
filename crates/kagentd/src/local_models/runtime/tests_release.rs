//! The release as data (section 13E.5). The answers are written from the facts file (`plans/facts-llama-releases.md` section 1a, the
//! sizes and digests of b13435 as the API gave them), from documentation, not recorded byte for byte: only the fields KAgent reads.

use serde_json::{json, Value};

use super::*;
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;

const CUDA: &str = "llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz";
const CUDART: &str = "cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64.tar.gz";
const CUDA_SUM: &str = "1d675766960981da835b23a5ef0031a2d86992b3782572a0123f34157f18ac52";
const CUDART_SUM: &str = "9c1068ed3402dffdea1e91656ca65b4f4d7be9360702275b5cba1a6337479eea";

fn asset(name: &str, size: u64, digest: Value) -> Value {
    json!({"name": name, "size": size, "digest": digest, "browser_download_url": format!("https://github.com/ggml-org/llama.cpp/releases/download/b13435/{name}"), "state": "uploaded"})
}

fn answer(assets: Vec<Value>) -> Value {
    json!({"tag_name": "b13435", "draft": false, "prerelease": true, "assets": assets})
}

fn good() -> Value {
    answer(vec![
        asset("llama-b13435-bin-ubuntu-vulkan-x64.tar.gz", 29_285_949, json!("sha256:ee501b9984abf969c13f98bf05b71046f8d15020fcf7049af11bc17769afc2e4")),
        asset(CUDA, 243_208_307, json!(format!("sha256:{CUDA_SUM}"))),
        asset(CUDART, 594_379_621, json!(format!("sha256:{CUDART_SUM}"))),
    ])
}

#[test]
fn a_good_answer_gives_the_built_names_addresses_and_sums() {
    let got = parse_release(&good(), "b13435", Backend::Cuda128, FILES).unwrap();
    assert_eq!(got.iter().map(|a| (a.name.as_str(), a.size, a.sha256.as_str())).collect::<Vec<_>>(), [(CUDA, 243_208_307, CUDA_SUM), (CUDART, 594_379_621, CUDART_SUM)]);
    assert_eq!(got[1].url, format!("https://github.com/ggml-org/llama.cpp/releases/download/b13435/{CUDART}"));
    // It agrees with the pinned table.
    assert_eq!(got, super::super::pins::pinned("b13435", Backend::Cuda128, FILES).unwrap());
    let vulkan = parse_release(&good(), "b13435", Backend::Vulkan, FILES).unwrap();
    assert_eq!(vulkan.len(), 1, "no runtime for Vulkan");
}

#[test]
fn tags_and_names_are_built_and_checked() {
    for ok in ["b1", "b13435", "b999999"] {
        assert!(valid_tag(ok), "{ok}");
    }
    for bad in ["", "b", "13435", "v1.2.0", "b1234567", "../x", "b1;rm", "b13435/../x", "B13435", "b13 435", "b١٣"] {
        assert!(!valid_tag(bad), "{bad}");
        assert!(asset_name(bad, Backend::Cpu, Part::Main).is_none(), "{bad}");
        assert!(parse_release(&good(), bad, Backend::Cuda128, FILES).is_err(), "{bad}");
    }
    assert_eq!(tag_number("b13435"), Some(13435));
    assert_eq!(asset_name("b13435", Backend::Cpu, Part::Cudart), None, "a runtime for CUDA builds only");
    assert_eq!(top_folder("b13435", Backend::Cuda128, Part::Main).as_deref(), Some("llama-b13435"));
    assert_eq!(top_folder("b13435", Backend::Cuda128, Part::Cudart).as_deref(), Some("cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64"));
    assert_eq!(parse_name(CUDART), Some(("b13435".into(), Backend::Cuda128, Part::Cudart)));
    assert_eq!(parse_name("llama-b13638-bin-ubuntu-x64.tar.gz"), Some(("b13638".into(), Backend::Cpu, Part::Main)));
    for bad in ["llama-b13435-bin-ubuntu-rocm-10.0-x64.tar.gz", "llama-b13435-bin-win-cpu-x64.zip", "llama-../x-bin-ubuntu-x64.tar.gz", "cudart-llama-b13435-bin-ubuntu-x64.tar.gz", "x.tar.gz", ""] {
        assert_eq!(parse_name(bad), None, "{bad}");
    }
}

#[test]
fn every_hostile_field_refuses() {
    let tag = "b13435";
    let with = |digest: Value| answer(vec![asset(CUDA, 243_208_307, digest), asset(CUDART, 594_379_621, json!(format!("sha256:{CUDART_SUM}")))]);
    for (digest, case) in [
        (json!(null), "null"),
        (json!(""), "empty"),
        (json!(format!("sha512:{CUDA_SUM}")), "another algorithm"),
        (json!(format!("sha256:{}", &CUDA_SUM[..63])), "short"),
        (json!(format!("sha256:{}", CUDA_SUM.to_uppercase())), "upper case"),
        (json!(format!("sha256:{CUDA_SUM}\n")), "a line break"),
        (json!(42), "a number"),
    ] {
        let e = parse_release(&with(digest), tag, Backend::Cuda128, FILES).unwrap_err();
        assert!(e.contains("publishes no SHA-256") && e.contains(CUDA), "{case}: {e}");
    }
    // A missing digest field.
    let mut missing = with(json!("x"));
    missing["assets"][0].as_object_mut().unwrap().remove("digest");
    assert!(parse_release(&missing, tag, Backend::Cuda128, FILES).unwrap_err().contains("publishes no SHA-256"));
    // Sizes.
    for size in [0, 3 * 1024 * 1024 * 1024] {
        let v = answer(vec![asset(CUDA, size, json!(format!("sha256:{CUDA_SUM}"))), asset(CUDART, 1, json!(format!("sha256:{CUDART_SUM}")))]);
        assert!(parse_release(&v, tag, Backend::Cuda128, FILES).unwrap_err().contains("is not accepted"), "{size}");
    }
    // Another release, a draft, no file, the same name twice, a near name.
    let mut other = good();
    other["tag_name"] = json!("b13638");
    assert!(parse_release(&other, tag, Backend::Cuda128, FILES).unwrap_err().contains("not the release"));
    let mut draft = good();
    draft["draft"] = json!(true);
    assert!(parse_release(&draft, tag, Backend::Cuda128, FILES).unwrap_err().contains("draft"));
    assert!(parse_release(&answer(vec![]), tag, Backend::Cuda128, FILES).unwrap_err().contains("no single file"));
    let twice = answer(vec![asset(CUDA, 1, json!(format!("sha256:{CUDA_SUM}"))), asset(CUDA, 2, json!(format!("sha256:{CUDA_SUM}")))]);
    assert!(parse_release(&twice, tag, Backend::Cuda128, FILES).unwrap_err().contains("no single file"));
    let near = answer(vec![asset(&format!("{CUDA}.sig"), 1, json!(format!("sha256:{CUDA_SUM}")))]);
    assert!(parse_release(&near, tag, Backend::Cuda128, FILES).is_err());
    // The answer's address is never used: the built one is.
    let mut hostile = good();
    for a in hostile["assets"].as_array_mut().unwrap() {
        a["browser_download_url"] = json!("https://evil.example/llama-server");
        a["url"] = json!("http://127.0.0.1:8080/x");
    }
    let got = parse_release(&hostile, tag, Backend::Cuda128, FILES).unwrap();
    assert!(got.iter().all(|a| a.url.starts_with("https://github.com/ggml-org/llama.cpp/releases/download/b13435/")), "{got:?}");
}

#[tokio::test]
async fn the_api_is_asked_once_and_a_large_answer_is_refused() {
    let hub = FakeHub::start().await;
    hub.json("/repos/ggml-org/llama.cpp/releases/tags/b13435", 200, good());
    let client = Hub::llama_for_test(hub.base());
    let got = fetch(&client, "b13435", Backend::Cuda128, FILES).await.unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(hub.seen().len(), 1, "one request");
    // A hostile tag is refused before anything is asked.
    assert!(fetch(&client, "../../x", Backend::Cuda128, FILES).await.is_err());
    assert_eq!(hub.seen().len(), 1);
    // An answer over 1 MiB.
    let big = answer(vec![json!({"name": "x".repeat(2 * 1024 * 1024)})]);
    hub.json("/repos/ggml-org/llama.cpp/releases/tags/b13436", 200, big);
    let e = fetch(&client, "b13436", Backend::Cuda128, FILES).await.unwrap_err();
    assert!(e.contains("larger than"), "{e}");
    hub.status("/repos/ggml-org/llama.cpp/releases/tags/b13437", 404);
    assert!(fetch(&client, "b13437", Backend::Cuda128, FILES).await.is_err());
}

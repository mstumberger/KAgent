//! The file route's headers and ranges (review 1 of media jobs, S4): nosniff, an inline name the daemon made, a streamed body with its
//! length, one byte range as a 206 and a range that does not fit as a 416.

use std::sync::Arc;

use kagent_core::session::artifacts::{ArtifactKind, JobFile, MadeBy};
use kagent_core::session::SessionStore;

use super::serve::range_of;
use super::tests::serve;

fn mp4() -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0x18];
    b.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2");
    b.extend((0..1000u32).map(|i| (i % 251) as u8));
    b
}

#[test]
fn a_range_is_read_as_one_span_of_the_file() {
    assert_eq!(range_of(None, 100), Ok(None));
    assert_eq!(range_of(Some("bytes=0-9"), 100), Ok(Some((0, 9))));
    assert_eq!(range_of(Some("bytes=90-"), 100), Ok(Some((90, 99))));
    assert_eq!(range_of(Some("bytes=-10"), 100), Ok(Some((90, 99))));
    assert_eq!(range_of(Some("bytes=50-500"), 100), Ok(Some((50, 99))));
    assert_eq!(range_of(Some("bytes=0-1,5-6"), 100), Ok(None), "several ranges: the whole file");
    for bad in ["bytes=100-", "bytes=9-3", "bytes=-0", "bytes=x-1", "bytes=-"] {
        assert_eq!(range_of(Some(bad), 100), Err(()), "{bad}");
    }
}

#[tokio::test]
async fn a_video_is_streamed_with_nosniff_a_made_name_and_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SessionStore::new(dir.path().to_path_buf()).unwrap());
    let id = store.create("t").await.unwrap().id;
    let bytes = mp4();
    let part = dir.path().join("x.part");
    std::fs::write(&part, &bytes).unwrap();
    let job = JobFile { expect: ArtifactKind::Video, made_by: MadeBy { provider: "gemini".into(), model: "omni".into() }, prompt: Some("x".into()), seconds: Some(6.0), aspect: Some("9:16".into()) };
    let a = store.put_artifact_file(&id, &part, job).await.unwrap();
    let url = format!("{}/sessions/{id}/artifacts/{}", serve(store.clone()).await, a.id);
    let client = reqwest::Client::new();
    let whole = client.get(&url).send().await.unwrap();
    assert_eq!(whole.status().as_u16(), 200);
    let h = whole.headers().clone();
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["content-disposition"], format!("inline; filename=\"{}.mp4\"", a.id).as_str());
    assert_eq!((h["content-type"].to_str().unwrap(), h["accept-ranges"].to_str().unwrap(), h["content-length"].to_str().unwrap()), ("video/mp4", "bytes", bytes.len().to_string().as_str()));
    assert_eq!(whole.bytes().await.unwrap().to_vec(), bytes);
    let part = client.get(&url).header("range", "bytes=100-199").send().await.unwrap();
    assert_eq!(part.status().as_u16(), 206);
    assert_eq!(part.headers()["content-range"], format!("bytes 100-199/{}", bytes.len()).as_str());
    assert_eq!(part.bytes().await.unwrap().to_vec(), bytes[100..200].to_vec());
    let over = client.get(&url).header("range", "bytes=99999-").send().await.unwrap();
    assert_eq!(over.status().as_u16(), 416);
    assert_eq!(over.headers()["content-range"], format!("bytes */{}", bytes.len()).as_str());
}

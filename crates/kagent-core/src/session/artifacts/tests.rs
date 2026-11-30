use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, _| if x % 7 < 3 { image::Rgb([20, 20, 20]) } else { image::Rgb([240, 240, 240]) });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

fn wav(seconds: f64) -> Vec<u8> {
    let rate = 8000u32;
    let pcm = vec![0u8; (f64::from(rate) * 2.0 * seconds) as usize];
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[1, 0, 1, 0]);
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&[2, 0, 16, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

async fn store() -> (tempfile::TempDir, SessionStore, String) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let meta = store.create("t").await.unwrap();
    (dir, store, meta.id)
}

fn by() -> MadeBy {
    MadeBy { provider: "openai".into(), model: "gpt-image".into() }
}

#[tokio::test]
async fn an_image_artifact_is_reencoded_kept_beside_the_images_and_deleted_with_the_session() {
    let (_d, store, id) = store().await;
    let a = store.put_artifact(&id, png(2000, 1000), by(), Some("a red fox".into()), None).await.unwrap();
    assert_eq!((a.kind, a.mime.as_str(), a.width, a.height), (ArtifactKind::Image, "image/png", Some(1568), Some(784)), "the rule of images: longest side 1568");
    assert_eq!((a.made_by.provider.as_str(), a.prompt.as_deref()), ("openai", Some("a red fox")));
    assert!(store.artifacts_dir(&id).join(format!("{}.png", a.id)).is_file() && store.artifacts_dir(&id) != store.images_dir(&id));
    assert_eq!(store.artifact_ref(&id, &a.id).await.unwrap(), a, "it survives a restart: the description is a file");
    let (bytes, same) = store.artifact_file(&id, &a.id).await.unwrap();
    assert_eq!((bytes.len() as u64, same.id), (a.bytes, a.id.clone()));
    assert_eq!(a.marker(), format!("::artifact{{id=\"{}\" kind=\"image\" w=\"1568\" h=\"784\"}}", a.id));
    store.delete(&id).await.unwrap();
    assert!(!store.artifacts_dir(&id).exists(), "the folder goes with the conversation");
}

#[tokio::test]
async fn audio_is_kept_as_it_came_with_its_length_and_the_limits_are_checks() {
    let (_d, store, id) = store().await;
    let w = wav(2.5);
    let a = store.put_artifact(&id, w.clone(), MadeBy::upload(), None, Some("note.wav".into())).await.unwrap();
    assert_eq!((a.kind, a.mime.as_str(), a.seconds, a.name.as_deref()), (ArtifactKind::Audio, "audio/wav", Some(2.5), Some("note.wav")));
    assert_eq!(store.artifact_file(&id, &a.id).await.unwrap().0, w, "audio is not re-encoded");
    assert!(a.marker().ends_with("kind=\"audio\" s=\"2.5\"}"));
    for (bytes, mime) in [(b"ID3\x03\0\0\0\0\0\0".to_vec(), "audio/mpeg"), (b"OggS\0\x02xxxxxxxx".to_vec(), "audio/ogg"), (b"fLaC\0\0\0\"xxxxxxxx".to_vec(), "audio/flac"), (b"\0\0\0\x20ftypM4A xxxx".to_vec(), "audio/mp4"), (vec![0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3, 4], "audio/webm")] {
        assert_eq!(audio_type(&bytes).map(|t| t.0), Some(mime));
        assert_eq!(store.put_artifact(&id, bytes, MadeBy::upload(), None, None).await.unwrap().mime, mime);
    }
    assert!(matches!(store.put_artifact(&id, b"just some text".to_vec(), MadeBy::upload(), None, None).await, Err(ArtifactError::UnsupportedType)), "415");
    let big = {
        let mut v = wav(0.1);
        v.resize(MAX_AUDIO_BYTES + 1, 0);
        v
    };
    assert!(matches!(store.put_artifact(&id, big, MadeBy::upload(), None, None).await, Err(ArtifactError::TooLarge(_, 24))), "413");
    assert!(matches!(store.artifact_ref(&id, "../../etc/passwd").await, Err(ArtifactError::NotFound(_))));
}

#[tokio::test]
async fn a_conversation_holds_at_most_200_artifacts() {
    let (_d, store, id) = store().await;
    let w = wav(0.05);
    for _ in 0..MAX_ARTIFACTS {
        store.put_artifact(&id, w.clone(), MadeBy::upload(), None, None).await.unwrap();
    }
    assert!(matches!(store.put_artifact(&id, w, MadeBy::upload(), None, None).await, Err(ArtifactError::Full)));
}

#[tokio::test]
async fn a_pdf_is_a_document_kept_as_it_came_within_forty_megabytes() {
    let (_d, store, id) = store().await;
    let pdf = b"%PDF-1.4\n1 0 obj\n<< >>\nendobj\n%%EOF\n".to_vec();
    assert!(is_pdf(&pdf) && !is_pdf(b"PDF-1.4") && !is_pdf(&wav(0.1)));
    let a = store.put_artifact(&id, pdf.clone(), MadeBy::upload(), None, Some("report.pdf".into())).await.unwrap();
    assert_eq!((a.kind, a.mime.as_str(), a.name.as_deref(), a.width, a.seconds), (ArtifactKind::Document, "application/pdf", Some("report.pdf"), None, None));
    assert!(store.artifacts_dir(&id).join(format!("{}.pdf", a.id)).is_file());
    assert_eq!(store.artifact_file(&id, &a.id).await.unwrap().0, pdf, "not re-encoded");
    assert_eq!(a.marker(), format!("::artifact{{id=\"{}\" kind=\"document\" bytes=\"{}\"}}", a.id, pdf.len()));
    let mut big = b"%PDF-1.7\n".to_vec();
    big.resize(MAX_PDF_BYTES + 1, 0);
    assert!(matches!(store.put_artifact(&id, big, MadeBy::upload(), None, None).await, Err(ArtifactError::TooLarge(_, 40))));
}

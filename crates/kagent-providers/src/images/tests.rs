use super::*;

// FIXTURES below are from documentation, not recorded (the OpenAI API reference: "Create image", "Create image edit" and the error object).
const B64_ANSWER: &str = r#"{"created":1713833628,"data":[{"b64_json":"aGVsbG8="},{"b64_json":"d29ybGQ="}],"usage":{"total_tokens":100}}"#;
const URL_ANSWER: &str = r#"{"created":1589478378,"data":[{"url":"https://example.invalid/img-1.png","revised_prompt":"a red fox"}]}"#;
const POLICY: &str = r#"{"error":{"code":"content_policy_violation","message":"Your request was rejected as a result of our safety system.","param":null,"type":"invalid_request_error"}}"#;
const MODERATION: &str = r#"{"error":{"code":"moderation_blocked","message":"Your request was rejected by the safety system.","type":"image_generation_user_error"}}"#;

#[test]
fn an_answer_has_base64_pictures_or_urls() {
    assert_eq!(parse_answer(B64_ANSWER).unwrap(), vec![Generated::Bytes(b"hello".to_vec()), Generated::Bytes(b"world".to_vec())]);
    assert_eq!(parse_answer(URL_ANSWER).unwrap(), vec![Generated::Url("https://example.invalid/img-1.png".into())]);
    for bad in ["not json", r#"{"data":[]}"#, r#"{"data":[{"b64_json":"%%%"}]}"#, r#"{"error":"x"}"#] {
        assert!(matches!(parse_answer(bad), Err(ImageError::Other(_))), "{bad}");
    }
}

#[test]
fn the_body_names_the_model_the_count_and_the_size_and_never_the_response_format() {
    let r = ImageRequest { model: "gpt-image-1".into(), prompt: "an icon".into(), n: 2, size: Some("1024x1024".into()), from: None };
    assert_eq!(generation_body(&r), json!({"model": "gpt-image-1", "prompt": "an icon", "n": 2, "size": "1024x1024"}));
    let r = ImageRequest { size: None, ..r };
    assert!(generation_body(&r).get("size").is_none() && generation_body(&r).get("response_format").is_none());
}

#[test]
fn errors_map_to_the_usual_classes_and_a_refusal_is_reported_as_that() {
    assert_eq!(ImageError::from_status(401, "{}"), ImageError::WrongKey);
    assert_eq!(ImageError::from_status(403, "{}"), ImageError::WrongKey);
    assert_eq!(ImageError::from_status(429, "{}"), ImageError::Quota);
    assert_eq!(ImageError::from_status(402, "{}"), ImageError::Quota);
    assert!(matches!(ImageError::from_status(503, "{}"), ImageError::Busy(_)));
    assert!(matches!(ImageError::from_status(400, r#"{"error":{"message":"bad size"}}"#), ImageError::Other(m) if m == "400: bad size"));
    for body in [POLICY, MODERATION] {
        let e = ImageError::from_status(400, body);
        assert!(matches!(&e, ImageError::Refused(why) if why.contains("safety system")), "{e:?}");
        let said = e.plain("OpenAI");
        assert!(said.starts_with("OpenAI refused the prompt (") && said.contains("safety system"), "{said}");
    }
    assert!(matches!(ImageError::from_status(400, r#"{"error":{"message":"Your prompt may violate our content policy"}}"#), ImageError::Refused(_)), "by the words when there is no code");
    assert!(ImageError::NoKey.plain("OpenAI").contains("needs an API key") && ImageError::Quota.plain("X").contains("used up"));
}

#[test]
fn what_the_answer_says_it_charged_is_read_in_micro_dollars_and_nothing_else_is_believed() {
    // FROM DOCUMENTATION (the OpenRouter usage accounting object), not recorded.
    assert_eq!(charged_of(r#"{"data":[],"usage":{"cost":0.038}}"#), Some(38_000));
    assert_eq!(charged_of(r#"{"data":[],"usage":{"cost":0}}"#), Some(0));
    for none in [B64_ANSWER, r#"{"usage":{"cost":-1}}"#, r#"{"usage":{"cost":"0.1"}}"#, r#"{"usage":{"cost":1e12}}"#, "not json"] {
        assert_eq!(charged_of(none), None, "{none}");
    }
}

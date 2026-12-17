use super::*;

#[test]
fn claude_receives_just_the_prompt_and_key_on_its_https_endpoint() {
    let client = client().unwrap();
    let req = claude_request(
        &client,
        "Synthetic draft",
        "example-model",
        "example-key",
        4096,
    )
    .unwrap()
    .build()
    .unwrap();
    assert_eq!(req.url().as_str(), CLAUDE_MESSAGES);
    assert_eq!(req.headers()["x-api-key"], "example-key");
    assert!(req.headers()["x-api-key"].is_sensitive());
    assert_eq!(req.headers()["anthropic-version"], "2023-06-01");
    let body: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"messages":[{"role":"user", "content":"Synthetic draft"}],"model":"example-model","max_tokens":4096})
    );
    assert!(claude_request(&client, "", "", "bad\nheader", 4096).is_err());
}

#[test]
fn ollama_uses_an_explicit_local_source_even_for_the_default_tag() {
    assert_eq!(local_model("llama3.2").unwrap(), "llama3.2:latest:local");
    assert_eq!(
        local_model("team/demo:3b:local").unwrap(),
        "team/demo:3b:local"
    );
    for name in [
        "demo:cloud",
        "x:8b-CLOUD",
        "x:cloud:local",
        "https://server/model",
        "x:local:local",
        "../m",
        "",
    ] {
        assert!(local_model(name).is_err(), "{name}");
    }
    let req = ollama_request(&client().unwrap(), "Synthetic draft", "demo:3b", 8192)
        .unwrap()
        .build()
        .unwrap();
    assert_eq!(req.url().as_str(), OLLAMA_CHAT);
    let body: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
    assert_eq!(body["model"], "demo:3b:local");
    assert_eq!(
        body["messages"],
        json!([{"role":"user","content":"Synthetic draft"}])
    );
    assert_eq!(body["stream"], false);
    assert_eq!(body["options"]["num_predict"], 8192);
    assert!(body.get("tools").is_none());
}

#[test]
fn returns_only_complete_assistant_text() {
    let mut usage = None;
    let claude = br#"{"content":[{"type":"thinking","thinking":"hidden"},{"type":"text","text":"Facts."}],"stop_reason":"end_turn"}"#;
    assert_eq!(claude_text(claude, &mut usage).unwrap(), "Facts.");
    assert_eq!(usage, None);
    let cut = br#"{"content":[{"type":"text","text":"part"}],"stop_reason":"max_tokens",
        "usage":{"input_tokens":6,"output_tokens":10,"cache_creation_input_tokens":4,"cache_read_input_tokens":15}}"#;
    assert!(claude_text(cut, &mut usage).is_err());
    assert_eq!(
        usage,
        Some(TokenUsage {
            input: 25,
            output: 10
        })
    );
    let ollama =
        br#"{"message":{"role":"assistant","content":"Facts."},"done":true,"done_reason":"stop",
        "prompt_eval_count":19,"prompt_eval_cached_count":7,"eval_count":4}"#;
    assert_eq!(ollama_text(ollama, &mut usage).unwrap(), "Facts.");
    assert_eq!(
        usage,
        Some(TokenUsage {
            input: 19,
            output: 4
        })
    );
    for reply in [
        br#"{"message":{"role":"assistant","content":"part"},"done":false}"#.as_slice(),
        br#"{"message":{"role":"assistant","content":"part"},"done":true,"done_reason":"length"}"#,
        br#"{"message":{"role":"assistant","content":" "},"done":true}"#,
    ] {
        assert!(ollama_text(reply, &mut usage).is_err());
        assert_eq!(usage, None);
    }
}

#[test]
fn malformed_token_counts_do_not_block_the_text_or_invent_usage() {
    let mut usage = None;
    let claude = br#"{"content":[{"type":"text","text":"OK"}],"stop_reason":"end_turn",
        "usage":{"input_tokens":18446744073709551615,"cache_read_input_tokens":1,"output_tokens":2}}"#;
    assert_eq!(claude_text(claude, &mut usage).unwrap(), "OK");
    assert_eq!(usage, None);
    let ollama = br#"{"message":{"role":"assistant","content":"OK"},"done":true,
        "prompt_eval_count":"unknown","eval_count":1}"#;
    assert_eq!(ollama_text(ollama, &mut usage).unwrap(), "OK");
    assert_eq!(usage, None);
}

#[tokio::test]
async fn http_errors_and_oversized_replies_never_become_drafts() {
    use tauri::http::Response as RawResponse;
    for (status, body) in [
        (307, b"sensitive remote body".to_vec()),
        (401, b"sensitive remote body".to_vec()),
        (200, vec![0; RESPONSE_LIMIT + 1]),
    ] {
        let response = RawResponse::builder().status(status).body(body).unwrap();
        let error = read_response(response.into(), Service::Claude)
            .await
            .unwrap_err();
        assert!(!error.contains("sensitive"));
    }
    let ok = RawResponse::new(b"small reply".to_vec());
    assert_eq!(
        read_response(ok.into(), Service::Ollama).await.unwrap(),
        b"small reply"
    );
}

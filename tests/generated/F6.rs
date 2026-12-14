fn reply(text: &str) -> serde_json::Value {
    match text {
        "hello\nworld" => serde_json::json! { { "greeting": true } },
        _ => serde_json::json! { { "greeting": false } },
    }
}

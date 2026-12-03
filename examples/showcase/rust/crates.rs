// Every crate works as it does in Rust, derives and async included.
// Here: serde, serde_json and tokio, from Cargo.toml.
use serde::Deserialize;
use tokio::time::{Duration, sleep};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    name: String,
    port: u16,
    #[serde(default)]
    health_check: bool,
}

const BODIES: [&str; 3] = [
    r#"{"name": "api", "port": 8080, "healthCheck": true}"#,
    r#"{"name": "web", "port": 3000}"#,
    r#"{"name": "db", "port": "five"}"#,
];

/// Stands in for a network call: waits, then answers with JSON.
async fn fetch(i: usize) -> &'static str {
    sleep(Duration::from_millis(10)).await;
    BODIES[i]
}

#[tokio::main]
async fn main() {
    let tasks = {
        let iter = IntoIterator::into_iter(0..BODIES.len());
        let mut out = Vec::with_capacity(iter.size_hint().0);
        for i in iter {
            out.push(tokio::spawn(fetch(i)));
        }
        out
    };
    for task in tasks {
        let body = task.await.expect("the task finished");
        match serde_json::from_str::<Service>(body) {
            Ok(s) => {
                println!(
                    "{}: port {}, health check {}",
                    s.name, s.port, s.health_check
                );
            }
            Err(e) => {
                println!("bad reply: {e}");
            }
        }
    }
}

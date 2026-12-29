//! The page observation of `capture_observed_page`, against a scripted CDP
//! server: it records every command, so the session, the page and the absence
//! of any extra work are checked without a browser.

use std::io::{Cursor, Read as _, Write as _};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _};
use rgaa_obscura::{AnalysisPageCapture, ObscuraBridge};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

/// `(method, sessionId, params)` of every command received.
type Log = Arc<Mutex<Vec<(String, Option<String>, Value)>>>;

fn png(width: u32, height: u32) -> String {
    let mut bytes = Cursor::new(Vec::new());
    image::RgbaImage::new(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
}

/// `frame_png` answers the viewport screenshots; `None` makes them fail.
async fn capture(
    observation: Option<Duration>,
    frame_png: Option<String>,
) -> (AnalysisPageCapture, Vec<(String, Option<String>, Value)>) {
    let cdp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_url = format!("ws://{}", cdp.local_addr().unwrap());
    let version = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = version.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = version.accept().unwrap();
        let _ = stream.read(&mut [0; 2048]);
        let body = json!({ "webSocketDebuggerUrl": ws_url }).to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    let log = Log::default();
    let journal = Arc::clone(&log);
    let still = png(4, 4);
    let server = tokio::spawn(async move {
        let (stream, _) = cdp.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(text))) = ws.next().await {
            let command: Value = serde_json::from_str(&text).unwrap();
            let method = command["method"].as_str().unwrap().to_owned();
            let session = command["sessionId"].as_str().map(str::to_owned);
            journal
                .lock()
                .unwrap()
                .push((method.clone(), session, command["params"].clone()));
            let result = match method.as_str() {
                "Target.createBrowserContext" => json!({"browserContextId": "context"}),
                "Target.createTarget" => json!({"targetId": "page-1"}),
                "Target.attachToTarget" => json!({"sessionId": "session-1"}),
                "Runtime.evaluate" => json!({"result": {"value": "{}"}}),
                "Accessibility.getFullAXTree" => json!({"nodes": []}),
                "Page.getLayoutMetrics" => json!({"cssContentSize": {"width": 4, "height": 4}}),
                "Page.captureScreenshot" if command["params"].get("clip").is_some() => {
                    json!({"data": still})
                }
                "Page.captureScreenshot" => match &frame_png {
                    Some(data) => json!({"data": data}),
                    None => json!({}),
                },
                _ => json!({}),
            };
            let reply = json!({"id": command["id"], "result": result});
            ws.send(Message::Text(reply.to_string())).await.unwrap();
            if method == "Page.navigate" {
                let event = json!({"method": "Page.loadEventFired", "params": {}});
                ws.send(Message::Text(event.to_string())).await.unwrap();
            }
        }
    });
    let page = ObscuraBridge::new()
        .with_port(port)
        .capture_observed_page("https://example.org/", observation)
        .await
        .expect("capture");
    server.await.unwrap();
    let log = log.lock().unwrap().clone();
    (page, log)
}

fn count(log: &[(String, Option<String>, Value)], method: &str) -> usize {
    log.iter().filter(|(name, _, _)| name == method).count()
}

#[tokio::test]
async fn without_observation_there_is_a_single_screenshot_and_no_frame() {
    let (page, log) = capture(None, Some(png(4, 4))).await;
    assert_eq!(count(&log, "Page.captureScreenshot"), 1, "{log:?}");
    assert_eq!(page.frames, Ok(Vec::new()));
}

#[tokio::test]
async fn frames_come_from_the_same_page_within_the_bounds() {
    let duration = Duration::from_millis(450);
    let (page, log) = capture(Some(duration), Some(png(2048, 2))).await;
    let frames = page.frames.expect("observation");
    // 450 ms at 10 frames per second at most: 0, 100, 200, 300, 400 ms.
    assert!((2..=5).contains(&frames.len()), "{}", frames.len());
    assert!(frames.iter().all(|f| f.t_s < duration.as_secs_f64()));
    assert!(frames.windows(2).all(|p| p[1].t_s - p[0].t_s >= 0.09));
    assert!(frames.iter().all(|f| (f.largeur, f.hauteur) == (1024, 1)));
    assert_eq!(count(&log, "Target.createTarget"), 1);
    assert_eq!(count(&log, "Target.attachToTarget"), 1);
    assert_eq!(count(&log, "Page.navigate"), 1);
    assert_eq!(count(&log, "Page.captureScreenshot"), frames.len() + 1);
    assert!(log
        .iter()
        .filter(|(method, _, _)| method == "Page.captureScreenshot")
        .all(|(_, session, _)| session.as_deref() == Some("session-1")));
}

#[tokio::test]
async fn a_failed_observation_keeps_the_still_capture() {
    let (page, _) = capture(Some(Duration::from_millis(200)), None).await;
    assert!(page.frames.is_err());
    assert_eq!(page.screenshot.width, 4);
}

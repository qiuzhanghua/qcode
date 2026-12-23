//! HTTP shell test: no network, a local TCP listener serves a recorded SSE body.

use futures_util::StreamExt;
use qcode_core::event::ContentBlock;
use qcode_core::provider::{
    CompletionRequest, Message, Provider, ProviderError, Role, StreamEvent,
};
use qcode_net::{Egress, EgressOptions};
use qcode_providers::{OpenAiCompatConfig, OpenAiCompatProvider};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

async fn serve_once(response: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local listener");
    let address = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buffer = [0u8; 8192];
        let _ = socket.read(&mut buffer).await;
        socket
            .write_all(response.as_bytes())
            .await
            .expect("write response");
        let _ = socket.shutdown().await;
    });

    format!("http://{address}/v1")
}

fn request() -> CompletionRequest {
    CompletionRequest {
        model: "test-model".to_string(),
        system: "be brief".to_string(),
        messages: vec![Message {
            role: Role::User,
            blocks: vec![ContentBlock::Text {
                text: "hi".to_string(),
            }],
            tool_call_id: None,
        }],
        tools: Vec::new(),
        max_output_tokens: None,
    }
}

fn provider(base_url: String) -> OpenAiCompatProvider {
    provider_with_proxy(base_url, None)
}

fn provider_with_proxy(base_url: String, proxy_url: Option<String>) -> OpenAiCompatProvider {
    OpenAiCompatProvider::new(OpenAiCompatConfig {
        name: "test".to_string(),
        base_url,
        api_key: Some("test-key".to_string()),
        stream_usage: true,
        proxy_url,
        extra_body: Default::default(),
        headers: Default::default(),
        images: false,
        max_output_tokens: None,
        replay_reasoning: false,
    })
    .expect("provider")
}

#[tokio::test]
async fn streams_text_over_http() {
    let body = include_str!("fixtures/openai_text.sse");
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
    );
    let base_url = serve_once(response).await;
    let provider = provider(base_url);

    let mut stream = provider
        .stream(request(), CancellationToken::new())
        .await
        .expect("start stream");

    let mut text = String::new();
    while let Some(item) = stream.next().await {
        if let StreamEvent::TextDelta(delta) = item.expect("stream item") {
            text.push_str(&delta);
        }
    }
    assert_eq!(text, "Hello world");
}

#[tokio::test]
async fn streams_through_the_egress_proxy() {
    let body = include_str!("fixtures/openai_text.sse");
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
    );
    let base_url = serve_once(response).await;
    let url = reqwest::Url::parse(&base_url).expect("url");
    let port = url.port().expect("port");
    let egress = Egress::start(EgressOptions {
        allow: vec![format!("127.0.0.1:{port}")],
        allow_private: true,
        ..EgressOptions::default()
    })
    .await
    .expect("egress");
    let provider = provider_with_proxy(base_url, Some(egress.proxy_url().to_string()));

    let mut stream = provider
        .stream(request(), CancellationToken::new())
        .await
        .expect("start stream");
    let mut text = String::new();
    while let Some(item) = stream.next().await {
        if let StreamEvent::TextDelta(delta) = item.expect("stream item") {
            text.push_str(&delta);
        }
    }
    assert_eq!(text, "Hello world");
}

#[tokio::test]
async fn maps_401_to_auth_error() {
    let response =
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string();
    let base_url = serve_once(response).await;
    let provider = provider(base_url);

    let error = match provider.stream(request(), CancellationToken::new()).await {
        Ok(_) => panic!("401 must not produce a stream"),
        Err(error) => error,
    };
    assert!(matches!(error, ProviderError::Auth(_)));
}

/// Read one HTTP request (headers + Content-Length body) off a local socket.
async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = socket.read(&mut chunk).await.expect("read request");
        if n == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(head_end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
            let content_length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if buffer.len() >= head_end + 4 + content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buffer).to_string()
}

fn request_body(request: &str) -> serde_json::Value {
    let body = request
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .expect("request has a body");
    serde_json::from_str(body).expect("request body is JSON")
}

/// vLLM-style gateways reject `max_tokens` above the model's `max_model_len`;
/// the adapter retries once with the reported ceiling instead of failing the
/// turn. This is the shape of the screenshot: max_tokens=393216 vs
/// max_model_len=262144.
#[tokio::test]
async fn retries_with_max_tokens_clamped_to_the_gateways_max_model_len() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local listener");
    let address = listener.local_addr().expect("local addr");
    let body = include_str!("fixtures/openai_text.sse").to_string();

    let server = tokio::spawn(async move {
        let mut bodies = Vec::new();
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let request = read_request(&mut socket).await;
            bodies.push(request_body(&request));
            let response = if attempt == 0 {
                let error = r#"{"error":{"message":"max_tokens=393216 cannot be greater than max_model_len=262144. Please request fewer output tokens. (parameter=max_tokens, value=393216)","type":"BadRequestError","param":"max_tokens","code":400}}"#;
                format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}",
                    error.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
                )
            };
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            let _ = socket.shutdown().await;
        }
        bodies
    });

    let provider = provider(format!("http://{address}/v1"));
    let mut stream = provider
        .stream(request(), CancellationToken::new())
        .await
        .expect("stream after the retry");
    let mut text = String::new();
    while let Some(item) = stream.next().await {
        if let StreamEvent::TextDelta(delta) = item.expect("stream item") {
            text.push_str(&delta);
        }
    }
    assert_eq!(text, "Hello world");

    let bodies = server.await.expect("server");
    assert_eq!(bodies.len(), 2, "one retry");
    assert_eq!(bodies[0]["max_tokens"], 393216);
    assert_eq!(
        bodies[1]["max_tokens"], 262144,
        "the retry asks for the ceiling the gateway named"
    );
}

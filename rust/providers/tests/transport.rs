use super::*;

async fn fixture_listener() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    (listener, url)
}

async fn read_local_request(stream: &mut tokio::net::TcpStream) -> Request {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    let mut headers = HashMap::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).await.unwrap();
        if header.trim().is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').unwrap();
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let size = headers
        .get("content-length")
        .map_or(0, |value| value.parse().unwrap());
    let mut body = vec![0; size];
    reader.read_exact(&mut body).await.unwrap();
    Request {
        line: line.trim().to_owned(),
        headers,
        body: String::from_utf8(body).unwrap(),
    }
}

async fn stalled_response(
    content_type: &'static str,
    encoding: Option<&'static str>,
    parts: Vec<Vec<u8>>,
) -> (
    String,
    tokio::sync::oneshot::Receiver<()>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (listener, url) = fixture_listener().await;
    let (sent, ready) = tokio::sync::oneshot::channel();
    let worker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_local_request(&mut stream).await;
        stream.write_all(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Encoding: {}\r\nContent-Length: 1048576\r\n\r\n",
            encoding.unwrap_or("identity")
        ).as_bytes()).await.unwrap();
        for part in parts {
            stream.write_all(&part).await.unwrap();
            tokio::task::yield_now().await;
        }
        sent.send(()).unwrap();
        let mut byte = [0];
        match stream.read(&mut byte).await {
            Ok(0) => {}
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
            other => panic!("expected canceled connection to close, got {other:?}"),
        }
    });
    (url, ready, worker)
}

async fn assert_stalled_writer_cancels(encoding: Option<&'static str>, parts: Vec<Vec<u8>>) {
    let (url, sent, cleanup) = stalled_response("text/event-stream", encoding, parts).await;
    let writer = fixture_writer(&url);
    let seen = tokio::sync::Notify::new();
    tokio::select! {
        _ = async { sent.await.unwrap(); seen.notified().await; } => {}
        reply = writer.rewrite_async("sample", 0.2, |fragment| {
            assert_eq!(fragment, "préface");
            seen.notify_one();
        }) => panic!("writer completed before cancellation: {reply:?}"),
        _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("writer did not deliver the first fragment"),
    }
    tokio::time::timeout(Duration::from_secs(1), cleanup)
        .await
        .expect("canceling the writer did not close the HTTP connection")
        .unwrap();
}

#[tokio::test]
async fn canceling_live_writer_closes_a_stalled_sse_response() {
    let first = format!(
        "data: {}\r\n\r\n",
        json!({"choices":[{"delta":{"content":"préface"}}]})
    );
    let bytes = first.as_bytes();
    let accent_start = first.find('é').unwrap() + 1;
    let carriage_return = first.find('\r').unwrap();
    assert_stalled_writer_cancels(
        None,
        vec![
            bytes[..accent_start].to_vec(),
            bytes[accent_start..=carriage_return].to_vec(),
            bytes[carriage_return + 1..].to_vec(),
        ],
    )
    .await;
}

#[tokio::test]
async fn canceling_live_judge_closes_response_and_leaves_request_receipt() {
    let (url, ready, cleanup) =
        stalled_response("application/json", None, vec![b"{\"model\":".to_vec()]).await;
    let scratch = crate::test_support::Scratch::new("jev-cancel");
    let dir = scratch.0.join("requests");
    let client = fixture_judge(&url, Some(dir.clone()));
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    let state = json!("sample");
    tokio::select! {
        result = client.ask_async(&state, &questions) => panic!("judge completed before cancellation: {result:?}"),
        result = ready => result.unwrap(),
        _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("judge never started reading the response"),
    }
    tokio::time::timeout(Duration::from_secs(1), cleanup)
        .await
        .expect("canceling the judge did not close the HTTP connection")
        .unwrap();
    assert!(dir.join("00001-request.json").exists());
    assert!(!dir.join("00001-response.json").exists());
}

#[tokio::test]
async fn canceling_judge_during_backoff_prevents_retry() {
    use tokio::io::AsyncWriteExt;
    let (listener, url) = fixture_listener().await;
    let client = fixture_judge(&url, None);
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    let state = json!("sample");
    let server = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_local_request(&mut stream).await;
        stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After-Ms: 500\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await.unwrap();
        drop(stream);
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    tokio::select! {
        _ = server => {}
        result = client.ask_async(&state, &questions) => panic!("judge completed before cancellation: {result:?}"),
        _ = tokio::time::sleep(Duration::from_secs(3)) => panic!("judge did not reach retryable response"),
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(700), listener.accept())
            .await
            .is_err()
    );
}

async fn encode_response(encoding: &str, body: &[u8]) -> Vec<u8> {
    use async_compression::tokio::write::{DeflateEncoder, GzipEncoder, ZlibEncoder, ZstdEncoder};
    use tokio::io::AsyncWriteExt;
    macro_rules! compress {
        ($encoder:ident) => {{
            let mut encoder = $encoder::new(Vec::new());
            encoder.write_all(body).await.unwrap();
            encoder.shutdown().await.unwrap();
            encoder.into_inner()
        }};
    }
    match encoding {
        "deflate-raw" => compress!(DeflateEncoder),
        "deflate" => compress!(ZlibEncoder),
        "gzip" => compress!(GzipEncoder),
        "zstd" => compress!(ZstdEncoder),
        other => panic!("unknown fixture encoder {other}"),
    }
}

async fn send_encoded(
    stream: &mut tokio::net::TcpStream,
    content_type: &str,
    encoding: &str,
    body: &[u8],
) {
    use tokio::io::AsyncWriteExt;
    stream.write_all(format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Encoding: {encoding}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
        body.len()
    ).as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
}

#[tokio::test]
async fn writer_reads_compressed_sse_and_reuses_the_connection() {
    let (listener, url) = fixture_listener().await;
    let compressed = encode_response("gzip", writer_reply().body.as_bytes()).await;
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        // Both requests must arrive on this first connection.
        for _ in 0..2 {
            let request = read_local_request(&mut stream).await;
            assert_eq!(request.line, "POST /chat/completions HTTP/1.1");
            assert_eq!(request.headers["connection"], "keep-alive");
            assert_eq!(request.headers["accept-encoding"], "gzip, deflate, zstd");
            send_encoded(&mut stream, "text/event-stream", "gzip", &compressed).await;
        }
    });
    let writer = fixture_writer(&url);
    tokio::time::timeout(Duration::from_secs(3), async {
        for _ in 0..2 {
            let mut raw = String::new();
            let reply = writer
                .rewrite_async("example", 0.5, |fragment| raw.push_str(fragment))
                .await
                .unwrap();
            assert!(raw.starts_with("{\"text\":\"préface"));
            assert_eq!(reply.text, "préface\nline");
            assert_eq!(reply.cost, 0.00003);
        }
        fixture.await.unwrap();
    })
    .await
    .expect("writer could not decode gzip and reuse its connection");
}

#[tokio::test]
async fn judge_reads_wrapped_raw_and_stacked_compression_on_one_connection() {
    let (listener, url) = fixture_listener().await;
    let raw = json!({"model": DEFAULT_JUDGE, "usage":{"cost": 0}, "answers":{"q":{"type":"noul","noul":0.99}}}).to_string();
    let raw = raw.as_bytes();
    let wrapped_deflate = encode_response("deflate", raw).await;
    let raw_deflate = encode_response("deflate-raw", raw).await;
    let gzip = encode_response("gzip", raw).await;
    let stack = encode_response("zstd", &gzip).await;
    let mut zstd_members = encode_response("zstd", &raw[..30]).await;
    zstd_members.extend(encode_response("zstd", &raw[30..]).await);
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        for (encoding, body) in [
            ("deflate", wrapped_deflate),
            ("deflate", raw_deflate),
            ("gZIP, ZsTd", stack),
            ("zstd", zstd_members),
        ] {
            let request = read_local_request(&mut stream).await;
            assert_eq!(request.line, "POST /v1/systemone HTTP/1.1");
            assert_eq!(request.headers["connection"], "keep-alive");
            assert_eq!(request.headers["accept-encoding"], "gzip, deflate, zstd");
            send_encoded(&mut stream, "application/json", encoding, &body).await;
        }
    });
    let client = fixture_judge(&url, None);
    let questions = Map::from_iter([("q".into(), noul(json!("Valid?"), Value::Null))]);
    tokio::time::timeout(Duration::from_secs(3), async {
        for _ in 0..4 {
            let result = client
                .ask_async(&json!("sample"), &questions)
                .await
                .unwrap();
            assert_eq!(result.answers()["q"]["noul"], 0.99);
        }
        fixture.await.unwrap();
    })
    .await
    .expect("judge could not decode compressed responses and reuse its connection");
}

#[tokio::test]
async fn catalog_requests_identity_and_closes_connection() {
    let (listener, url) = fixture_listener().await;
    let compressed = encode_response("gzip", br#"{"data":[{"id":"glm-5.3-flash"}]}"#).await;
    let fixture = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = read_local_request(&mut stream).await;
        assert_eq!(request.line, "GET /v1/models HTTP/1.1");
        assert_eq!(request.headers["connection"], "close");
        assert_eq!(request.headers["accept-encoding"], "identity");
        send_encoded(&mut stream, "application/json", "gzip", &compressed).await;
        use tokio::io::AsyncReadExt;
        assert_eq!(stream.read(&mut [0; 1]).await.unwrap(), 0);
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        let result = tokio::task::spawn_blocking(move || {
            list_models_at(
                provider("zai-coding").unwrap(),
                &format!("{url}/v1/models"),
                "synthetic",
            )
        })
        .await
        .unwrap();
        assert!(
            result
                .unwrap_err()
                .message
                .ends_with(" did not return JSON")
        );
        fixture.await.unwrap();
    })
    .await
    .expect("catalog request stalled");
}

#[tokio::test]
async fn writer_delivers_flushed_compressed_fragment_before_end_and_cancels() {
    use async_compression::tokio::write::GzipEncoder;
    use tokio::io::AsyncWriteExt;
    let first = format!(
        "data: {}\n\n",
        json!({"choices":[{"delta":{"content":"préface"}}]})
    );
    let mut encoder = GzipEncoder::new(Vec::new());
    encoder.write_all(first.as_bytes()).await.unwrap();
    encoder.flush().await.unwrap();
    let compressed = encoder.get_ref().clone();
    assert_stalled_writer_cancels(Some("gzip"), vec![compressed]).await;
}

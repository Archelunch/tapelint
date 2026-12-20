use std::io::Write;

pub fn mock_provider(
    count: usize,
    provider: &'static str,
    check: fn(serde_json::Value),
) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for mut socket in listener.incoming().flatten().take(count) {
            let mut reader = BufReader::new(&socket);
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                assert!(!line.contains("do-not-forward"));
                if line.trim().is_empty() {
                    break;
                }
                if let Some(len) = line.to_lowercase().strip_prefix("content-length:") {
                    length = len.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            check(serde_json::from_slice(&body).unwrap());
            let reply = serde_json::json!({
                "provider":provider,
                "choices":[{"finish_reason":"stop","message":{"content":"private mock content"}}]
            })
            .to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    (url, server)
}

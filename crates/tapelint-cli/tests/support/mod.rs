use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

pub fn accept(listener: &TcpListener) -> TcpStream {
    let timeout = Duration::from_secs(15);
    let deadline = Instant::now() + timeout;
    listener.set_nonblocking(true).unwrap();
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(timeout)).unwrap();
                socket.set_write_timeout(Some(timeout)).unwrap();
                return socket;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "missing mock provider request");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("mock provider accept failed: {e}"),
        }
    }
}

pub fn mock_provider(
    count: usize,
    provider: &'static str,
    check: fn(serde_json::Value),
) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{BufRead, BufReader, Read};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for _ in 0..count {
            let mut socket = accept(&listener);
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

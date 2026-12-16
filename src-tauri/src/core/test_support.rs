use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Minimal HTTP/1.1 test server: serves `routes` (path -> body) and counts
/// requests. Bodies may contain the `{{BASE}}` placeholder, which is replaced
/// with the server base URL at response time. Test-only; never in release.
pub struct TestServer {
    pub base_url: String,
    requests: Arc<AtomicUsize>,
}

impl TestServer {
    pub fn request_count(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

const BASE_PLACEHOLDER: &[u8] = b"{{BASE}}";

pub async fn spawn_file_server(routes: &[(&str, &[u8])]) -> TestServer {
    let route_map: HashMap<String, Vec<u8>> = routes
        .iter()
        .map(|(path, body)| ((*path).to_owned(), body.to_vec()))
        .collect();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test server");
    let address = listener.local_addr().expect("test server address");
    let base_url = format!("http://{address}");
    let server_base_url = base_url.clone();
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = route_map.clone();
            let counter = counter.clone();
            let request_base_url = base_url.clone();
            tokio::spawn(async move {
                let mut buffer = [0u8; 4096];
                let Ok(read) = socket.read(&mut buffer).await else {
                    return;
                };
                if read == 0 {
                    return;
                }
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                counter.fetch_add(1, Ordering::SeqCst);

                let (status, body): (&str, Vec<u8>) = match routes.get(path) {
                    Some(body) => {
                        let body = if body
                            .windows(BASE_PLACEHOLDER.len())
                            .any(|window| window == BASE_PLACEHOLDER)
                        {
                            String::from_utf8_lossy(body)
                                .replace("{{BASE}}", &request_base_url)
                                .into_bytes()
                        } else {
                            body.clone()
                        };
                        ("200 OK", body)
                    }
                    None => ("404 Not Found", b"not found".to_vec()),
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    TestServer {
        base_url: server_base_url,
        requests,
    }
}

/// Scripted test server: responds to every request (any method/path) by
/// popping the next queued `(status, body)` response. Ideal for multi-step
/// protocol tests such as device code polling and token exchange chains.
pub struct ScriptedServer {
    pub base_url: String,
    queue: Arc<Mutex<VecDeque<(u16, String)>>>,
    requests: Arc<AtomicUsize>,
}

impl ScriptedServer {
    pub fn push(&self, status: u16, body: impl Into<String>) {
        self.queue
            .lock()
            .expect("queue lock")
            .push_back((status, body.into()));
    }

    pub fn request_count(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

pub async fn spawn_scripted_server(responses: Vec<(u16, String)>) -> ScriptedServer {
    let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test server");
    let address = listener.local_addr().expect("test server address");
    let base_url = format!("http://{address}");
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();
    let server_queue = queue.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let counter = counter.clone();
            let queue = server_queue.clone();
            tokio::spawn(async move {
                let mut buffer = [0u8; 8192];
                let _ = socket.read(&mut buffer).await;
                counter.fetch_add(1, Ordering::SeqCst);

                let (status, body) = queue
                    .lock()
                    .expect("queue lock")
                    .pop_front()
                    .unwrap_or((500, "no more scripted responses".to_owned()));
                let header = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    ScriptedServer {
        base_url,
        queue,
        requests,
    }
}

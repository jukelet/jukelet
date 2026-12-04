//! The exchange of the node's HTTPS client (ADR 0031): a request whose answer is read whole, for a source that speaks
//! to the API of its service.

use jukelet_core::request::Method;
use jukelet_host::http::{Answer, Outgoing, exchange, exchange_bounded};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

/// A server on this machine that gives `answer` to one request and hands the request over as it came.
fn server(answer: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sender, received) = mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut request = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            request.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        request.push_str(&String::from_utf8(body).unwrap());
        reader.get_mut().write_all(answer.as_bytes()).unwrap();
        let _ = sender.send(request);
    });
    (url, received)
}

fn header<'a>(answer: &'a Answer, name: &str) -> Option<&'a str> {
    (answer.headers.iter())
        .find(|(header, _)| header == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn a_refusal_is_an_answer_with_its_headers_and_its_body() {
    jukelet_host::http::reach_this_machine();
    let (url, received) = server(
        "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"slow\":1}\r\n",
    );
    let answer = exchange(&Outgoing {
        method: Method::Post,
        url: format!("{url}/things?kind=made-up"),
        headers: vec![("Authorization".into(), "Bearer made-up-token".into())],
        body: Some("a=b".into()),
    })
    .expect("a refusal is an answer");
    assert_eq!(answer.status, 429);
    assert_eq!(header(&answer, "retry-after"), Some("7"));
    assert_eq!(answer.body, b"{\"slow\":1}\r\n");

    let request = received.recv().unwrap();
    assert!(request.starts_with("POST /things?kind=made-up HTTP/1.1\r\n"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer made-up-token\r\n")
    );
    assert!(request.ends_with("\r\n\r\na=b"));
}

#[test]
fn a_redirect_is_the_answer_and_is_not_followed() {
    jukelet_host::http::reach_this_machine();
    let (url, _received) = server(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let answer = exchange(&Outgoing {
        method: Method::Get,
        url,
        headers: Vec::new(),
        body: None,
    })
    .unwrap();
    assert_eq!(answer.status, 302);
    assert_eq!(
        header(&answer, "location"),
        Some("http://127.0.0.1:9/elsewhere")
    );
}

#[test]
fn a_server_that_is_not_there_is_a_failure_that_names_no_address() {
    jukelet_host::http::reach_this_machine();
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let failed = exchange(&Outgoing {
        method: Method::Get,
        url: format!("http://127.0.0.1:{port}/secret-path"),
        headers: Vec::new(),
        body: None,
    })
    .expect_err("nothing listens there");
    assert!(!failed.kind.contains("secret-path"), "{}", failed.kind);
}

/// A server on this machine that reads the head of one request and then does what the test says with the
/// connection.
fn server_that(then: impl FnOnce(std::net::TcpStream) + Send + 'static) -> Outgoing {
    jukelet_host::http::reach_this_machine();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/things", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        then(reader.into_inner());
    });
    Outgoing {
        method: Method::Get,
        url,
        headers: Vec::new(),
        body: None,
    }
}

#[test]
fn an_exchange_ends_when_its_time_is_over() {
    let (done, wait) = mpsc::channel::<()>();
    let request = server_that(move |stream| {
        // Nothing is answered while the test waits.
        let _ = wait.recv();
        drop(stream);
    });
    let began = std::time::Instant::now();
    let failed = exchange_bounded(&request, Duration::from_millis(300), 1024)
        .expect_err("the server does not answer");
    assert_eq!(failed.kind, "no answer in time");
    assert!(began.elapsed() < Duration::from_secs(5));
    drop(done);

    // The time is for the whole exchange: a body that does not come to its end is not waited for either.
    let (done, wait) = mpsc::channel::<()>();
    let request = server_that(move |mut stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nbegun");
        let _ = wait.recv();
    });
    let failed = exchange_bounded(&request, Duration::from_millis(300), 1024)
        .expect_err("the body does not end");
    assert_eq!(failed.kind, "no answer in time");
    drop(done);
}

#[test]
fn an_answer_larger_than_is_taken_is_a_failure() {
    let answer = |length: usize| {
        move |mut stream: std::net::TcpStream| {
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&vec![b'a'; length]);
        }
    };
    let within = Duration::from_secs(15);
    let taken = exchange_bounded(&server_that(answer(1024)), within, 1024).unwrap();
    assert_eq!(taken.body.len(), 1024);
    let failed = exchange_bounded(&server_that(answer(1025)), within, 1024)
        .expect_err("one byte more than is taken");
    assert_eq!(failed.kind, "the answer is larger than is taken");
}

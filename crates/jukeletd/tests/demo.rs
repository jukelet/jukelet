//! Demo mode as a contributor meets it (S-11): the built program, started with one command, answering over
//! HTTP on this machine, with no account, no device and no network.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The running program; it is stopped when the test ends, also when the test fails.
struct Demo {
    program: Child,
    address: String,
    /// What the program prints after its first line. Kept open until a test closes it, because a program
    /// whose reader went away is a case of its own.
    output: Option<BufReader<std::process::ChildStdout>>,
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// Starts `jukeletd demo` on a free port with its files in a folder of this test.
fn start(folder: &Path) -> Demo {
    start_with(folder, &[])
}

/// As [`start`], with more options.
fn start_with(folder: &Path, options: &[&str]) -> Demo {
    let _ = std::fs::remove_dir_all(folder);
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["demo", "--port", "0", "--dir"])
        .arg(folder)
        .args(options)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts");
    // The first line says where the demo is.
    let mut line = String::new();
    let mut output = BufReader::new(program.stdout.take().unwrap());
    output.read_line(&mut line).unwrap();
    let address = line
        .trim()
        .strip_prefix("Jukelet demo is running at http://")
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .to_owned();
    Demo {
        program,
        address,
        output: Some(output),
    }
}

/// One HTTP request; returns the status and the body.
fn request(address: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).expect("the demo accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream
        .write_all(format!("{head}{body}").as_bytes())
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let status = answer
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .expect("a status");
    let body = answer
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default();
    (status, body)
}

#[test]
fn one_command_starts_a_node_that_shows_tiles_and_plays() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo");
    let demo = start(&folder);

    // The tunes were written, and they are sound files.
    for tune in [
        "Lullabies/Twinkle, Twinkle.wav",
        "Lullabies/Brother John.wav",
        "Classics/Ode to Joy.wav",
        "Practice/Scale.wav",
    ] {
        let file = std::fs::read(folder.join("media").join(tune))
            .unwrap_or_else(|error| panic!("{tune}: {error}"));
        assert_eq!(
            (&file[..4], &file[8..12]),
            (&b"RIFF"[..], &b"WAVE"[..]),
            "{tune}"
        );
        assert!(
            file.len() > 100_000,
            "{tune} is {} bytes: a few seconds of sound",
            file.len()
        );
    }

    // The virtual deck shows the four tunes, named after their files.
    let (status, screen) = request(
        &demo.address,
        "GET",
        "/api/v1/queries/surface.screen?surface=deck",
        "",
    );
    assert_eq!(status, 200, "{screen}");
    for label in ["Twinkle, Twinkle", "Brother John", "Ode to Joy", "Scale"] {
        assert!(
            screen.contains(&format!("\"label\":\"{label}\"")),
            "{label} is missing in {screen}"
        );
    }
    assert!(
        screen.contains("\"rows\":2") && screen.contains("\"columns\":3"),
        "{screen}"
    );

    // A press plays: the file goes to the simulated browser output through the file server.
    let press = r#"{"surface":"deck","key":0}"#;
    assert_eq!(
        request(
            &demo.address,
            "POST",
            "/api/v1/commands/surface.press",
            press
        )
        .0,
        200
    );
    let start = Instant::now();
    loop {
        let (_, playing) = request(
            &demo.address,
            "GET",
            "/api/v1/queries/playback.now-playing?output=demo/browser",
            "",
        );
        if playing.contains("\"state\":\"playing\"") {
            assert!(
                playing.contains("\"title\":\"Twinkle, Twinkle\""),
                "{playing}"
            );
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "still {playing}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (_, screen) = request(
        &demo.address,
        "GET",
        "/api/v1/queries/surface.screen?surface=deck",
        "",
    );
    assert!(
        screen.contains("\"text\":\"Twinkle, Twinkle, playing\""),
        "{screen}"
    );
}

#[test]
fn a_mistake_on_the_command_line_is_explained() {
    let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["demo", "--loud"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("demo has no option '--loud'") && said.contains("Usage: jukeletd demo"),
        "{said}"
    );

    let version = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout),
        format!("jukeletd {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_port_that_is_taken_is_reported_and_the_program_ends() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo-port");
    let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["demo", "--port", &port, "--dir"])
        .arg(&folder)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains(&format!("cannot listen on 127.0.0.1:{port}")),
        "{said}"
    );
}

#[test]
fn the_demo_keeps_running_when_nobody_reads_what_it_prints() {
    // As `jukeletd demo | head -1` does: the reader takes the first line and goes away.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo-unread");
    let mut demo = start(&folder);
    demo.output = None;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        demo.program.try_wait().unwrap(),
        None,
        "the program is still running"
    );
    let (status, _) = request(
        &demo.address,
        "GET",
        "/api/v1/queries/surface.screen?surface=deck",
        "",
    );
    assert_eq!(status, 200, "and its node still answers");
}

#[test]
fn a_demo_that_requires_signing_in_says_its_setup_code_and_answers_nobody_else() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo-sign-in");
    let mut demo = start_with(&folder, &["--require-sign-in"]);
    let address = demo.address.clone();
    let mut output = demo.output.take().unwrap();
    let mut said = String::new();
    while !said.contains("the setup code ") {
        assert_ne!(output.read_line(&mut said).unwrap(), 0, "{said}");
    }
    assert!(said.contains("Every caller signs in"), "{said}");

    // A program of this machine that did not sign in is nobody: it may learn that, and set the demo up.
    let (status, body) = request(&address, "GET", "/api/v1/queries/session.status", "");
    assert_eq!(
        (status, body.as_str()),
        (200, r#"{"caller":"nobody","setup-needed":true}"#)
    );
    let (status, body) = request(
        &address,
        "GET",
        "/api/v1/queries/surface.screen?surface=deck",
        "",
    );
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("not-signed-in"), "{body}");
}

/// With the made-up service, the demo has a Spotify source whose account is signed in from a page of the demo, with
/// the code the service's page would give: the program answers for the service itself, without a network.
#[cfg(feature = "spotify")]
#[test]
fn the_made_up_service_signs_an_account_in_from_a_page_of_the_demo() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("demo-made-up-service");
    let demo = start_with(&folder, &["--made-up-service"]);
    let (status, overview) = request(&demo.address, "GET", "/api/v1/queries/node.overview", "");
    assert_eq!(status, 200, "{overview}");
    assert!(
        overview.contains(
            "\"plugin\":\"spotify\",\"redirect\":\"https://auth.jukelet.org/callback\",\"refuses\":false,\
             \"source\":\"music\""
        )
            && overview.contains("\"account\":\"family\"")
            && overview.contains("\"signed-in\":false"),
        "{overview}"
    );
    // A page of the demo begins the sign-in: its origin is in the state, after the check.
    let page = format!("http://{}", demo.address);
    let begin = format!("{{\"source\":\"music\",\"account\":\"family\",\"origin\":\"{page}\"}}");
    let (status, begun) = command(&demo.address, "account.sign-in.begin", &page, &begin);
    assert_eq!(status, 200, "{begun}");
    assert!(
        begun.contains("\"open\":\"https://accounts.example/authorize?client_id="),
        "{begun}"
    );
    assert!(
        begun.contains("redirect_uri=https%3A%2F%2Fauth.jukelet.org%2Fcallback"),
        "{begun}"
    );
    let (_, state) = begun.split_once("&state=").expect("a state");
    let state = state.split('&').next().unwrap();
    // The page completes it with the code it was sent; the made-up service is asked on another thread.
    let complete = format!("{{\"state\":\"{state}\",\"code\":\"made-up-code\"}}");
    let started = Instant::now();
    let completed = loop {
        let (status, completed) =
            command(&demo.address, "account.sign-in.complete", &page, &complete);
        assert_eq!(status, 200, "{completed}");
        if !completed.contains("\"pending\"") {
            break completed;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{completed}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(completed.contains("\"state\":\"signed-in\""), "{completed}");
    assert!(
        completed.contains("\"who\":\"Ada (made up)\""),
        "{completed}"
    );
}

/// A command sent as a page of the demo sends it: with the page's origin.
#[cfg(feature = "spotify")]
fn command(address: &str, name: &str, origin: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).expect("the demo accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let head = format!(
        "POST /api/v1/commands/{name} HTTP/1.1\r\nHost: {address}\r\nOrigin: {origin}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream
        .write_all(format!("{head}{body}").as_bytes())
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let status = (answer.split(' ').nth(1))
        .and_then(|status| status.parse().ok())
        .expect("a status");
    let body = (answer.split_once("\r\n\r\n"))
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default();
    (status, body)
}
